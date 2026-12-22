//! `Spy`: for an `rdil_core::Signal` (DIL's `dil_test_spy.h`): records the
//! argument of every emission.
//!
//! ```text
//! let spy = Spy::new(&mut controller.show_error);
//! controller.connect(cx);
//! compare!(spy.count(), 1);
//! compare!(spy.at(0), "no roaster".to_string());
//! verify!(spy.wait(500));          // turns the loop until the next one arrives
//! ```
//!
//! A component's own signals, by name through its reflection tables (DIL's
//! `SignalSpy`), come with the screen tests (R6).

use rdil_core::signal::{Connection, Signal};
use std::cell::RefCell;
use std::rc::Rc;

/// Records every emission of one signal until it is dropped.
pub struct Spy<A> {
    seen: Rc<RefCell<Vec<A>>>,
    conn: Connection,
}

impl<A> core::fmt::Debug for Spy<A> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Spy({} seen)", self.seen.borrow().len())
    }
}

impl<A: Clone + 'static> Spy<A> {
    pub fn new<C: 'static>(signal: &mut Signal<C, A>) -> Self {
        let seen: Rc<RefCell<Vec<A>>> = Rc::default();
        let s = seen.clone();
        let conn = signal.connect(move |_cx, a: &A| s.borrow_mut().push(a.clone()));
        Spy { seen, conn }
    }

    /// Emissions seen so far.
    pub fn count(&self) -> usize {
        self.seen.borrow().len()
    }

    /// The argument of emission `i`.
    pub fn at(&self, i: usize) -> A {
        self.seen.borrow()[i].clone()
    }

    /// Every argument seen, emptying the record.
    pub fn take(&self) -> Vec<A> {
        core::mem::take(&mut *self.seen.borrow_mut())
    }

    /// Turns the loop until another emission arrives or `ms` pass; whether one did.
    pub fn wait(&self, ms: u64) -> bool {
        let before = self.count();
        crate::wait_until(|| self.count() > before, ms)
    }
}

impl<A> Drop for Spy<A> {
    fn drop(&mut self) {
        self.conn.disconnect();
    }
}
