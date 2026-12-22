//! A thread of its own in an OLE apartment, with a message loop, that runs the work posted
//! to it (an app's devclip objects' thread, D95): COM objects made there live there, and other
//! programs' calls to them wait there, never on a window's thread.
//!
//! The work waits in a queue of the thread's own; a posted message only wakes the loop (no
//! pointer goes through a message another process could forge). `run_waiting()`, on the
//! thread itself, runs what is queued while it waits for something else.

use core::ffi::c_void;
use core::ptr::null_mut;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, mpsc};

const WM_QUIT: u32 = 0x0012;
const WM_USER: u32 = 0x0400;
/// WM_APP + 0x51: "work is queued"
const RUN: u32 = 0x8000 + 0x51;
const PM_NOREMOVE: u32 = 0;
const PM_REMOVE: u32 = 1;

use crate::win::RawMsg as Msg;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetMessageW(m: *mut Msg, h: *mut c_void, from: u32, to: u32) -> i32;
    fn PeekMessageW(m: *mut Msg, h: *mut c_void, from: u32, to: u32, remove: u32) -> i32;
    fn TranslateMessage(m: *const Msg) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn PostThreadMessageW(tid: u32, msg: u32, w: usize, l: isize) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn OleInitialize(reserved: *mut c_void) -> i32;
    fn OleUninitialize();
}

type Job = Box<dyn FnOnce() + Send>;
type Queue = Arc<Mutex<VecDeque<Job>>>;

thread_local! {
    /// The queue of the StaThread this thread is, when it is one.
    static MINE: RefCell<Option<Queue>> = const { RefCell::new(None) };
}

fn take(q: &Queue) -> Option<Job> {
    q.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
}

/// A thread in an OLE apartment, running posted work in order.
#[derive(Clone)]
pub struct StaThread {
    tid: u32,
    queue: Queue,
}

impl StaThread {
    /// Starts it, and waits until its queue is there. None when no thread could be had.
    pub fn start(name: &str) -> Option<StaThread> {
        let queue: Queue = Arc::new(Mutex::new(VecDeque::new()));
        let (tx, rx) = mpsc::channel();
        let q = queue.clone();
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                // SAFETY: plain calls; the apartment is kept for the thread's life.
                unsafe { OleInitialize(null_mut()) };
                let mut msg = Msg::new();
                // its message queue made before it is said to be up
                // SAFETY: a MSG to write.
                unsafe { PeekMessageW(&mut msg, null_mut(), WM_USER, WM_USER, PM_NOREMOVE) };
                MINE.with(|m| *m.borrow_mut() = Some(q.clone()));
                // SAFETY: a plain query.
                let _ = tx.send(unsafe { GetCurrentThreadId() });
                // SAFETY: the loop's MSG, read and dispatched in turn.
                while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
                    if msg.message == RUN && msg.hwnd.is_null() {
                        while let Some(job) = take(&q) {
                            job();
                        }
                        continue;
                    }
                    // SAFETY: as above.
                    unsafe {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                MINE.with(|m| *m.borrow_mut() = None);
                // SAFETY: balances OleInitialize.
                unsafe { OleUninitialize() };
            })
            .ok()?;
        rx.recv().ok().map(|tid| StaThread { tid, queue })
    }

    /// Whether the calling thread is this one.
    pub fn is_current(&self) -> bool {
        // SAFETY: a plain query.
        unsafe { GetCurrentThreadId() == self.tid }
    }

    /// `f` queued for the thread. False when the thread is gone.
    pub fn post(&self, f: impl FnOnce() + Send + 'static) -> bool {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).push_back(Box::new(f));
        // SAFETY: a plain call; the message carries nothing.
        unsafe { PostThreadMessageW(self.tid, RUN, 0, 0) != 0 }
    }

    /// `f` run on the thread, waited for: its answer. Run at once on the thread itself. None
    /// when it could not be run there.
    pub fn run<R: Send + 'static>(&self, f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
        if self.is_current() {
            return Some(f());
        }
        let (tx, rx) = mpsc::channel();
        if !self.post(move || {
            let _ = tx.send(f());
        }) {
            return None;
        }
        rx.recv().ok()
    }

    /// The loop ended (what is queued after this is never run).
    pub fn quit(&self) {
        // SAFETY: a plain call.
        unsafe { PostThreadMessageW(self.tid, WM_QUIT, 0, 0) };
    }
}

/// On a StaThread: the work queued for it, run now (while it waits for something else).
/// Elsewhere nothing. Its wake-up messages stay in the queue and find nothing more to do.
pub fn run_waiting() {
    let Some(q) = MINE.with(|m| m.borrow().clone()) else { return };
    let mut msg = Msg::new();
    // (the wake-ups for what is run here, taken too: hwnd -1 is the thread's own messages)
    // SAFETY: a MSG to write.
    while unsafe { PeekMessageW(&mut msg, -1isize as *mut c_void, RUN, RUN, PM_REMOVE) } != 0 {}
    while let Some(job) = take(&q) {
        job();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_there_in_order() {
        let t = StaThread::start("sta-test").unwrap();
        assert!(!t.is_current());
        // SAFETY: a plain query.
        let there = t.run(|| unsafe { GetCurrentThreadId() }).unwrap();
        assert_eq!(there, t.tid);
        let seen = Arc::new(Mutex::new(Vec::new()));
        for i in 0..5 {
            let s = seen.clone();
            assert!(t.post(move || s.lock().unwrap().push(i)));
        }
        // a run from the thread itself runs at once; one waiting meanwhile is run by run_waiting
        let t2 = t.clone();
        let s = seen.clone();
        assert_eq!(t.run(move || {
            let s2 = s.clone();
            t2.post(move || s2.lock().unwrap().push(99));
            run_waiting();
            t2.run(|| 7).unwrap()
        }), Some(7));
        assert_eq!(*seen.lock().unwrap(), [0, 1, 2, 3, 4, 99]);
        t.quit();
    }
}
