//! A completion handler that answers once (websocket.rs's, shared): a block literal of our
//! own carrying one captured word, a pointer to an `Arc` of the waiter, released by the
//! block's function when it runs. The system copies the block to the heap; a plain pointer
//! needs no copy helper. A handler never called leaves its waiter alive (it is small).

#![allow(clippy::undocumented_unsafe_blocks)]

use core::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[link(name = "System")]
unsafe extern "C" {
    static _NSConcreteStackBlock: [*const c_void; 32];
}

const BLOCK_HAS_SIGNATURE: i32 = 1 << 30;

#[repr(C)]
pub(crate) struct Descriptor {
    pub(crate) reserved: usize,
    pub(crate) size: usize,
    pub(crate) signature: *const i8,
}

// SAFETY: immutable statics of the descriptor's own.
unsafe impl Sync for Descriptor {}

#[repr(C)]
pub(crate) struct Literal {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    pub(crate) invoke: *const c_void,
    descriptor: *const Descriptor,
    ctx: *const c_void,
}

/// One answer a handler gives.
pub(crate) struct Waiter<T> {
    v: Mutex<Option<T>>,
    cv: Condvar,
}

impl<T> Default for Waiter<T> {
    fn default() -> Self {
        Waiter { v: Mutex::new(None), cv: Condvar::new() }
    }
}

impl<T> Waiter<T> {
    pub(crate) fn set(&self, v: T) {
        *self.v.lock().unwrap_or_else(|p| p.into_inner()) = Some(v);
        self.cv.notify_all();
    }

    pub(crate) fn wait(&self, timeout: Option<Duration>) -> Option<T> {
        let g = self.v.lock().unwrap_or_else(|p| p.into_inner());
        let mut g = match timeout {
            Some(t) => self.cv.wait_timeout_while(g, t, |v| v.is_none()).unwrap_or_else(|p| p.into_inner()).0,
            None => self.cv.wait_while(g, |v| v.is_none()).unwrap_or_else(|p| p.into_inner()),
        };
        g.take()
    }
}

/// The waiter a block's literal carries.
///
/// # Safety
/// `block` is one of the literals made by [`block_for`] with a `Waiter<T>`, and this is
/// its one call.
pub(crate) unsafe fn take_waiter<T>(block: *const Literal) -> Arc<Waiter<T>> {
    // SAFETY: per the contract: ctx is Arc::into_raw of a Waiter<T>, given back once.
    unsafe { Arc::from_raw((*block).ctx as *const Waiter<T>) }
}

/// A block literal on the stack whose function is `invoke`, carrying `w`. Passed straight
/// to the method that takes it (which copies it).
pub(crate) fn block_for<T>(invoke: *const c_void, descriptor: &'static Descriptor, w: &Arc<Waiter<T>>) -> Literal {
    // (the address of the runtime's class for stack blocks)
    let isa = (&raw const _NSConcreteStackBlock).cast::<c_void>();
    Literal { isa, flags: BLOCK_HAS_SIGNATURE, reserved: 0, invoke, descriptor, ctx: Arc::into_raw(w.clone()) as *const c_void }
}

impl Descriptor {
    /// A descriptor for a [`Literal`] of this signature ("v@?@").
    pub(crate) const fn new(signature: &'static core::ffi::CStr) -> Descriptor {
        Descriptor { reserved: 0, size: size_of::<Literal>(), signature: signature.as_ptr() }
    }
}
