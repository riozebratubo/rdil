//! Signals (DIL's `dil::Signal`), for code: a component or any object owns a
//! `Signal<C, A>`; listeners are closures called with the context and the argument.
//!
//! ```text
//! pub struct Thermostat { pub changed: Signal<Cx, f64> }
//!
//! let c = t.changed.connect(|cx, v| log(cx, *v));          // lives as long as t
//! t.changed.connect_to(panel, |p: &mut Panel, cx, v| p.show(cx, *v)); // dropped when panel goes
//! t.changed.connect_queued(|cx, v| later(cx, *v));          // at the top of the next frame
//! t.changed.emit(cx, &21.5);
//! ```
//!
//! Emitting calls the listeners connected when it starts, in the order they connected.
//! A listener disconnected meanwhile (through its `Connection`) is not called. Emitting
//! to nobody is one test (`links` is `None`).
//!
//! What DIL's raw pointers did is done by handles here (D13): `connect_to(handle, ...)`
//! reaches its component through `Handle::update` (so it is safe if the component is
//! running), and the link dies once the component is gone. A plain object that is not a
//! component owns a `Receiver`, and its links die when it is dropped. Another thread
//! never touches a signal: it posts (`post::Poster`) a closure that emits.

use crate::entity::{EntityHost, Handle};
use crate::post::PostHost;
use std::cell::Cell;
use std::rc::Rc;

struct LinkState {
    live: Cell<bool>,
}

type Listener<C, A> = Box<dyn FnMut(&mut C, &A)>;

struct Link<C: 'static, A: 'static> {
    state: Rc<LinkState>,
    f: Listener<C, A>,
}

/// A signal with an argument of type `A` (a tuple for several, `()` for none), heard by
/// listeners that take the context `C`.
pub struct Signal<C: 'static, A: 'static> {
    // Boxed on purpose: a signal is 8 bytes (as DIL's is) rather than a Vec's 24, and a
    // component declares many signals that nobody listens to.
    #[allow(clippy::box_collection)]
    links: Option<Box<Vec<Link<C, A>>>>,
}

impl<C: 'static, A: 'static> Default for Signal<C, A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C: 'static, A: 'static> core::fmt::Debug for Signal<C, A> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Signal({} listeners)", self.listeners())
    }
}

impl<C: 'static, A: 'static> Signal<C, A> {
    pub const fn new() -> Self {
        Signal { links: None }
    }

    fn add(&mut self, f: Listener<C, A>) -> Rc<LinkState> {
        let state = Rc::new(LinkState { live: Cell::new(true) });
        self.links.get_or_insert_with(Default::default).push(Link { state: state.clone(), f });
        state
    }

    /// A listener for as long as the signal lives (or until its connection is
    /// disconnected).
    pub fn connect(&mut self, f: impl FnMut(&mut C, &A) + 'static) -> Connection {
        Connection(Some(self.add(Box::new(f))))
    }

    /// A listener that belongs to a `Receiver`: dropped when the receiver is.
    pub fn connect_receiver(&mut self, receiver: &mut Receiver, f: impl FnMut(&mut C, &A) + 'static) -> Connection {
        let s = self.add(Box::new(f));
        receiver.links.push(s.clone());
        Connection(Some(s))
    }

    /// The number of live listeners.
    pub fn listeners(&self) -> usize {
        self.links.as_ref().map_or(0, |l| l.iter().filter(|l| l.state.live.get()).count())
    }

    /// Whether anything listens.
    pub fn connected(&self) -> bool {
        self.listeners() > 0
    }

    /// Drops every listener.
    pub fn disconnect_all(&mut self) {
        if let Some(links) = self.links.take() {
            for l in links.iter() {
                l.state.live.set(false);
            }
        }
    }

    /// `other`'s listeners after this one's, in their order (what a signal taken out to be
    /// emitted gathers again: listeners connected while it ran, D82).
    pub fn append(&mut self, mut other: Signal<C, A>) {
        if let Some(more) = other.links.take() {
            self.links.get_or_insert_with(Default::default).extend(*more);
        }
    }

    /// Calls every listener connected now, in the order they connected.
    pub fn emit(&mut self, cx: &mut C, a: &A) {
        let Some(links) = self.links.as_mut() else { return };
        let mut dead = false;
        for l in links.iter_mut() {
            if l.state.live.get() {
                (l.f)(cx, a);
            } else {
                dead = true;
            }
            // a listener may have disconnected this or a later one
            dead |= !l.state.live.get();
        }
        if dead {
            links.retain(|l| l.state.live.get());
            if links.is_empty() {
                self.links = None;
            }
        }
    }
}

/// A signal that goes takes its connections with it: each says so (DIL's stale
/// `Connection` once its sender is destroyed; found porting tests/runtime-signals, R18).
impl<C: 'static, A: 'static> Drop for Signal<C, A> {
    fn drop(&mut self) {
        self.disconnect_all();
    }
}

impl<C: EntityHost, A: 'static> Signal<C, A> {
    /// A listener that is a component's: called through `Handle::update` (queued if the
    /// component is running, D13), and dropped once the component is gone.
    pub fn connect_to<T: 'static>(
        &mut self,
        target: Handle<T>,
        f: impl FnMut(&mut T, &mut C, &A) + Clone + 'static,
    ) -> Connection
    where
        A: Clone,
    {
        let cell: Rc<Cell<Option<Rc<LinkState>>>> = Rc::new(Cell::new(None));
        let me = cell.clone();
        let s = self.add(Box::new(move |cx: &mut C, a: &A| {
            if !target.is_alive(cx) {
                if let Some(s) = me.take() {
                    s.live.set(false);
                }
                return;
            }
            let mut f = f.clone();
            let a = a.clone();
            target.update(cx, move |t, cx| f(t, cx, &a));
        }));
        cell.set(Some(s.clone()));
        Connection(Some(s))
    }
}

impl<C: PostHost, A: Clone + 'static> Signal<C, A> {
    /// A listener called at the top of the next frame, with the argument copied, and not
    /// at all if it is disconnected by then (DIL's `dil::queued`).
    pub fn connect_queued(&mut self, f: impl FnMut(&mut C, &A) + 'static) -> Connection {
        let f = Rc::new(core::cell::RefCell::new(f));
        let cell: Rc<Cell<Option<Rc<LinkState>>>> = Rc::new(Cell::new(None));
        let me = cell.clone();
        let s = self.add(Box::new(move |cx: &mut C, a: &A| {
            let a = a.clone();
            let f = f.clone();
            let state = me.take();
            me.set(state.clone());
            cx.posted().post_local(move |cx: &mut C| {
                if state.as_ref().is_some_and(|s| s.live.get()) {
                    (f.borrow_mut())(cx, &a);
                }
            });
        }));
        cell.set(Some(s.clone()));
        Connection(Some(s))
    }
}

/// One connection, as `connect` returns it. Clone it freely; dropping it leaves the
/// connection as it is (as in DIL). One that has gone answers false.
#[derive(Clone, Default)]
pub struct Connection(Option<Rc<LinkState>>);

impl core::fmt::Debug for Connection {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Connection({})", if self.connected() { "connected" } else { "gone" })
    }
}

impl Connection {
    pub fn connected(&self) -> bool {
        self.0.as_ref().is_some_and(|s| s.live.get())
    }

    pub fn disconnect(&mut self) {
        if let Some(s) = self.0.take() {
            s.live.set(false);
        }
    }
}

/// A connection that disconnects when it is dropped.
#[derive(Default, Debug)]
pub struct ScopedConnection(Connection);

impl From<Connection> for ScopedConnection {
    fn from(c: Connection) -> Self {
        ScopedConnection(c)
    }
}

impl ScopedConnection {
    pub fn connected(&self) -> bool {
        self.0.connected()
    }
    pub fn disconnect(&mut self) {
        self.0.disconnect()
    }
    /// Gives the connection back without disconnecting it.
    pub fn release(mut self) -> Connection {
        core::mem::take(&mut self.0)
    }
}

impl Drop for ScopedConnection {
    fn drop(&mut self) {
        self.0.disconnect();
    }
}

/// What makes a plain object a receiver: the listeners connected with
/// `connect_receiver(&mut obj.receiver, ...)` are dropped when it is.
#[derive(Default)]
pub struct Receiver {
    links: Vec<Rc<LinkState>>,
}

impl core::fmt::Debug for Receiver {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Receiver({} links)", self.links.len())
    }
}

impl Receiver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drops every listener connected to this receiver.
    pub fn disconnect_all(&mut self) {
        for s in self.links.drain(..) {
            s.live.set(false);
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.disconnect_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::Entities;
    use crate::post::{Posted, run_posted};

    #[derive(Default)]
    struct Cx {
        ents: Entities<Cx>,
        posted: Posted<Cx>,
        heard: Vec<String>,
    }
    impl EntityHost for Cx {
        fn entities(&mut self) -> &mut Entities<Self> {
            &mut self.ents
        }
        fn entities_ref(&self) -> &Entities<Self> {
            &self.ents
        }
    }
    impl PostHost for Cx {
        fn posted(&mut self) -> &mut Posted<Self> {
            &mut self.posted
        }
    }

    #[test]
    fn connect_emit_in_order() {
        let mut cx = Cx::default();
        let mut s: Signal<Cx, i32> = Signal::new();
        s.emit(&mut cx, &0); // nobody: nothing
        s.connect(|cx, v| cx.heard.push(format!("a{v}")));
        s.connect(|cx, v| cx.heard.push(format!("b{v}")));
        s.emit(&mut cx, &1);
        assert_eq!(cx.heard, ["a1", "b1"]);
        assert_eq!(s.listeners(), 2);
    }

    #[test]
    fn disconnect_and_scoped() {
        let mut cx = Cx::default();
        let mut s: Signal<Cx, ()> = Signal::new();
        let mut c = s.connect(|cx, _| cx.heard.push("x".into()));
        {
            let _scoped: ScopedConnection = s.connect(|cx, _| cx.heard.push("y".into())).into();
            s.emit(&mut cx, &());
        }
        assert_eq!(cx.heard, ["x", "y"]);
        assert!(c.connected());
        c.disconnect();
        assert!(!c.connected());
        s.emit(&mut cx, &());
        assert_eq!(cx.heard.len(), 2);
        assert!(!s.connected());
    }

    #[test]
    fn listener_disconnects_a_later_one() {
        let mut cx = Cx::default();
        let mut s: Signal<Cx, ()> = Signal::new();
        let later: Rc<core::cell::RefCell<Connection>> = Default::default();
        let l2 = later.clone();
        s.connect(move |cx, _| {
            cx.heard.push("first".into());
            l2.borrow_mut().disconnect();
        });
        *later.borrow_mut() = s.connect(|cx, _| cx.heard.push("second".into()));
        s.emit(&mut cx, &());
        assert_eq!(cx.heard, ["first"], "a listener disconnected during the emit is not called");
    }

    #[test]
    fn receiver_drops_its_links() {
        let mut cx = Cx::default();
        let mut s: Signal<Cx, ()> = Signal::new();
        let mut r = Receiver::new();
        let c = s.connect_receiver(&mut r, |cx, _| cx.heard.push("r".into()));
        drop(r);
        assert!(!c.connected());
        s.emit(&mut cx, &());
        assert!(cx.heard.is_empty());
    }

    struct Panel {
        shown: Vec<f64>,
    }

    #[test]
    fn connect_to_component_dies_with_it() {
        let mut cx = Cx::default();
        let p = cx.ents.insert(Panel { shown: vec![] });
        let mut s: Signal<Cx, f64> = Signal::new();
        let c = s.connect_to(p, |panel: &mut Panel, _cx, v| panel.shown.push(*v));
        s.emit(&mut cx, &1.5);
        assert_eq!(p.read(&cx).unwrap().shown, [1.5]);
        p.remove(&mut cx);
        s.emit(&mut cx, &2.5);
        assert!(!c.connected(), "the link died with its component");
        assert_eq!(s.listeners(), 0);
    }

    #[test]
    fn queued_runs_next_frame_unless_disconnected() {
        let mut cx = Cx::default();
        let mut s: Signal<Cx, i32> = Signal::new();
        s.connect_queued(|cx, v| cx.heard.push(format!("q{v}")));
        let mut gone = s.connect_queued(|cx, v| cx.heard.push(format!("g{v}")));
        s.emit(&mut cx, &7);
        assert!(cx.heard.is_empty(), "not during the emit");
        gone.disconnect();
        run_posted(&mut cx);
        assert_eq!(cx.heard, ["q7"]);
    }
}
