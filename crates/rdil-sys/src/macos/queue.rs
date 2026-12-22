//! A serial dispatch queue that runs Rust closures (DIL's run_on / run_after / run_sync in
//! dil_bt_apple.mm): what rdil-bt's CoreBluetooth hub lives on.

#![allow(clippy::undocumented_unsafe_blocks)]

use core::ffi::{c_char, c_void};

#[link(name = "System")]
unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attr: *mut c_void) -> *mut c_void;
    fn dispatch_async_f(q: *const c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_after_f(when: u64, q: *const c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_sync_f(q: *mut c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_time(when: u64, delta: i64) -> u64;
}

type Job = Box<dyn FnOnce() + Send>;

/// A serial queue, made once and kept for the process (its timers may outlive any owner).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Queue(usize);

// SAFETY: a dispatch queue is usable from any thread.
unsafe impl Send for Queue {}
// SAFETY: as above.
unsafe impl Sync for Queue {}

extern "C" fn run_job(ctx: *mut c_void) {
    // SAFETY: ctx is a Box<Job> made by async_ / after, run once.
    let f = unsafe { Box::from_raw(ctx as *mut Job) };
    f();
}

extern "C" fn run_borrowed(ctx: *mut c_void) {
    // SAFETY: ctx is the &mut dyn FnMut sync() holds for the call.
    let f = unsafe { &mut *(ctx as *mut &mut dyn FnMut()) };
    f();
}

impl Queue {
    pub fn new(label: &core::ffi::CStr) -> Queue {
        Queue(unsafe { dispatch_queue_create(label.as_ptr(), core::ptr::null_mut()) } as usize)
    }

    /// The dispatch_queue_t, for an API that takes one.
    pub fn raw(self) -> *mut c_void {
        self.0 as *mut c_void
    }

    /// `f` on the queue, after what is there.
    pub fn run(self, f: impl FnOnce() + Send + 'static) {
        let job: Box<Job> = Box::new(Box::new(f));
        unsafe { dispatch_async_f(self.raw(), Box::into_raw(job) as *mut c_void, run_job) };
    }

    /// `f` on the queue in `ms` milliseconds.
    pub fn after(self, ms: i64, f: impl FnOnce() + Send + 'static) {
        let job: Box<Job> = Box::new(Box::new(f));
        let when = unsafe { dispatch_time(0, ms.max(0) * 1_000_000) };
        unsafe { dispatch_after_f(when, self.raw(), Box::into_raw(job) as *mut c_void, run_job) };
    }

    /// `f` on the queue, waited for. Never from the queue itself.
    pub fn sync(self, mut f: impl FnMut()) {
        let mut r: &mut dyn FnMut() = &mut f;
        unsafe { dispatch_sync_f(self.raw(), &mut r as *mut &mut dyn FnMut() as *mut c_void, run_borrowed) };
    }
}
