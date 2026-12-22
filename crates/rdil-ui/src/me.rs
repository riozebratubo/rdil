//! A native body's way back to its component later (D77): DIL's `Screen* screen = &s;`
//! captured by a callback that writes the screen when an answer lands.
//!
//! `self.me()` in a native body is a copyable token (`<Comp>Me`, written by rdilc for a
//! component whose native code asks for it); `me.with(cx, |s| s.set_busy(false))` queues
//! the closure here, keyed by the component's root item, and wants a frame. The component
//! takes its closures in that frame's `run_later` pass and runs each with its own native
//! view -- the frame's real context and its holder -- then recomputes, as a handler's
//! writes are, and asks for one more frame: a holder reads a held component's properties
//! by polling, so what a held component wrote reaches its holder's bindings there. A
//! component that is gone never takes them: what nobody took for [`STALE_FRAMES`] frames
//! is dropped.

use crate::Cx;
use crate::item::ItemId;
use std::any::Any;

/// Frames a queued closure waits for its component before it is dropped.
pub const STALE_FRAMES: u64 = 600;

#[derive(Default)]
struct Queue {
    items: Vec<(ItemId, u64, Box<dyn Any>)>,
}

/// Queues `f` (a `Box<dyn FnOnce(&mut <Comp>Native<'_>)>`, boxed again as `Any`) for the
/// component whose root is `root`.
pub fn push(cx: &mut Cx, root: ItemId, f: Box<dyn Any>) {
    let now = cx.frame_serial();
    cx.module::<Queue>().items.push((root, now, f));
    // (from outside a frame, as a network answer is: the loop is woken now)
    cx.want_frame_in(0.0);
}

/// The next closure queued for `root`, oldest first.
pub fn take(cx: &mut Cx, root: ItemId) -> Option<Box<dyn Any>> {
    let now = cx.frame_serial();
    let q = cx.module::<Queue>();
    if q.items.is_empty() {
        return None;
    }
    q.items.retain(|(_, at, _)| now.saturating_sub(*at) <= STALE_FRAMES);
    let i = q.items.iter().position(|(r, _, _)| *r == root)?;
    Some(q.items.remove(i).2)
}

/// How many closures wait (tests).
pub fn pending(cx: &mut Cx) -> usize {
    cx.module::<Queue>().items.len()
}
