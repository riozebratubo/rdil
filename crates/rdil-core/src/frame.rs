//! What a frame loop runs besides drawing (DIL's `add_frame_task_hook` / `run_frame_tasks`,
//! dil.h): hooks a module installs once -- completions of work done on other threads, a
//! network layer's answers -- run on the frame thread at the top of every frame.
//!
//! The host owns them (`FrameHost`): the real runtime's loop, or a test's headless host,
//! whose `pump` turns the loop by itself.

use std::sync::Arc;

/// A context that holds frame-task hooks.
pub trait FrameHost: Sized + 'static {
    fn frame_tasks(&mut self) -> &mut FrameTasks<Self>;
}

/// As many hooks as DIL allows (dil.h's kMaxFrameTaskHooks).
pub const MAX_FRAME_TASK_HOOKS: usize = 16;

/// One installed hook: what it is (its function's own type) and how to run it.
type Hook<C> = (core::any::TypeId, Arc<dyn Fn(&mut C) + Send + Sync>);

/// The installed hooks, in the order they were added.
///
/// A hook is known by its function's type, not its address: Rust does not promise that a
/// function has one address (a copy per codegen unit, and Miri gives each use its own), so
/// a hook added twice from two places could be installed twice and fill the 16 (R20).
pub struct FrameTasks<C> {
    hooks: Vec<Hook<C>>,
}

impl<C> Default for FrameTasks<C> {
    fn default() -> Self {
        FrameTasks { hooks: Vec::new() }
    }
}

impl<C> core::fmt::Debug for FrameTasks<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "FrameTasks({} hooks)", self.hooks.len())
    }
}

impl<C> FrameTasks<C> {
    /// Installs `run`, a function or a closure that captures nothing; a hook already
    /// installed is not installed twice. False (and an error logged) past
    /// [`MAX_FRAME_TASK_HOOKS`].
    ///
    /// Only something of its own type, with no size, is taken (a compile error otherwise):
    /// every `fn(&mut C)` pointer shares one type, so two different ones would look alike.
    pub fn add<F>(&mut self, run: F) -> bool
    where
        F: Fn(&mut C) + Send + Sync + 'static,
        C: 'static,
    {
        const { assert!(core::mem::size_of::<F>() == 0, "a frame task is a function or a closure that captures nothing") };
        let id = core::any::TypeId::of::<F>();
        if self.hooks.iter().any(|h| h.0 == id) {
            return true;
        }
        if self.hooks.len() < MAX_FRAME_TASK_HOOKS {
            self.hooks.push((id, Arc::new(run)));
            return true;
        }
        crate::log::error("rdil", "more than 16 frame hooks; this one is not installed");
        false
    }

    pub fn len(&self) -> usize {
        self.hooks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty()
    }

    /// Runs the hooks `of` the context once, in the order they were installed. A hook
    /// installed while they run waits for the next call.
    pub fn run(cx: &mut C, of: impl Fn(&mut C) -> &mut FrameTasks<C>) {
        let hooks: Vec<_> = of(cx).hooks.iter().map(|h| h.1.clone()).collect();
        for h in hooks {
            h(cx);
        }
    }
}

/// Runs every frame task once ([`FrameTasks::run`]).
pub fn run_frame_tasks<C: FrameHost>(cx: &mut C) {
    let _t = crate::trace::scope("frame tasks");
    FrameTasks::run(cx, C::frame_tasks);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Cx {
        tasks: FrameTasks<Cx>,
        ran: Vec<u8>,
    }

    impl FrameHost for Cx {
        fn frame_tasks(&mut self) -> &mut FrameTasks<Cx> {
            &mut self.tasks
        }
    }

    fn one(cx: &mut Cx) {
        cx.ran.push(1);
    }

    fn two(cx: &mut Cx) {
        cx.ran.push(2);
        cx.frame_tasks().add(one); // already there: not twice
    }

    #[test]
    fn hooks_run_in_order_once_each() {
        let mut cx = Cx::default();
        assert!(cx.frame_tasks().add(one));
        assert!(cx.frame_tasks().add(two));
        assert!(cx.frame_tasks().add(one));
        assert_eq!(cx.tasks.len(), 2);
        run_frame_tasks(&mut cx);
        run_frame_tasks(&mut cx);
        assert_eq!(cx.ran, [1, 2, 1, 2]);
    }
}
