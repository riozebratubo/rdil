//! Room to recurse (dilc's dil_stack.h).
//!
//! The parser, sema and the emitter walk the tree by recursion, and a tree is as deep as
//! what was written. On the 1 MB stack a Windows process starts with, a file nested 200
//! deep overflowed with no word. So the compiler runs on a thread whose stack is big
//! enough for anything the parser lets through (parser.rs's limits), and the parser says
//! so in words when something is deeper than that.

/// What dilc's main gives it: 256 MB, reserved rather than committed.
pub const COMPILER_STACK: usize = 256 << 20;

/// Runs `f` to its end on a thread with `bytes` of stack; on this thread when no such
/// thread can be made.
pub fn run_with_stack<R: Send + 'static>(bytes: usize, f: impl FnOnce() -> R + Send + 'static) -> R {
    // the closure goes to the thread, or comes back here if the thread cannot start
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(f)));
    let inner = slot.clone();
    let spawned = std::thread::Builder::new().stack_size(bytes).spawn(move || {
        let f = inner.lock().unwrap_or_else(|e| e.into_inner()).take().expect("run once");
        f()
    });
    match spawned {
        Ok(h) => h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
        Err(_) => {
            let f = slot.lock().unwrap_or_else(|e| e.into_inner()).take().expect("not run");
            f()
        }
    }
}
