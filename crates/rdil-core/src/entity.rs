//! The component store (DECISIONS.md D13, GPUI's pattern).
//!
//! Every component instance is an entry here. Code outside a component holds a
//! `Handle<T>`: a typed, generational id, `Copy`, valid as long as the component lives
//! and harmless after (it reaches nothing). To change a component, code calls
//! `handle.update(cx, |c, cx| ...)`: the component is *leased* out of the store for
//! the call, a pointer move, so the closure can borrow it and the whole context at the
//! same time.
//!
//! Re-entry: an `update` of a component that is already leased (it is running, and
//! something it called reaches back to it) is queued, and runs as soon as the running
//! call returns, in order (D13). `try_update` does not queue: it answers `None`.
//!
//! A component removed while it is leased is dropped when its lease ends.
//!
//! Lent (D65): a leased component that emitted a signal is LENT to the store while its
//! holder's handler runs ([`Handle::lend`]): the store keeps a pointer to it, and any
//! `try_update`, `update`, `get` or `read` of its handle in that time -- at any depth, in a
//! function the handler called -- reaches it at once, as DIL's C++ reaches the sender. The
//! store hands out one reference at a time (the pointer is taken while it is used), and the
//! lender's own `&mut` is borrowed by `lend` for the whole time (UNSAFE_LEDGER entry 6).

use crate::arena::{Arena, Idx};
use core::any::Any;
use core::marker::PhantomData;
use std::collections::VecDeque;

/// A context that holds a component store: what `Handle`'s methods take.
pub trait EntityHost: Sized + 'static {
    fn entities(&mut self) -> &mut Entities<Self>;
    fn entities_ref(&self) -> &Entities<Self>;
}

type Deferred<C> = Box<dyn FnOnce(&mut C)>;

struct Entry<C: 'static> {
    /// `None` while leased (or before `insert_with` fills it).
    value: Option<Box<dyn Any>>,
    /// Removed while leased: dropped when the lease ends.
    removed: bool,
    /// Updates that arrived while it was leased, run when the lease ends.
    deferred: VecDeque<Deferred<C>>,
    /// While leased: the component itself, lent to the store by [`Handle::lend`] (D65).
    lent: Option<*mut dyn Any>,
}

/// The components of one app (or one test), reached by `Handle<T>`.
pub struct Entities<C: 'static> {
    arena: Arena<Entry<C>>,
    #[cfg(debug_assertions)]
    reentry_seen: std::collections::HashSet<(&'static str, u32, u32)>,
}

impl<C: 'static> Default for Entities<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C: 'static> core::fmt::Debug for Entities<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Entities(len {})", self.arena.len())
    }
}

/// What `Handle::update` did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Updated {
    /// The closure ran.
    Ran,
    /// The component was running: the closure runs when that call returns.
    Deferred,
    /// The component is gone: the closure was dropped.
    Gone,
}

impl<C: 'static> Entities<C> {
    pub fn new() -> Self {
        Entities {
            arena: Arena::new(),
            #[cfg(debug_assertions)]
            reentry_seen: Default::default(),
        }
    }

    pub fn len(&self) -> usize {
        self.arena.len()
    }

    pub fn is_empty(&self) -> bool {
        self.arena.is_empty()
    }

    pub fn insert<T: 'static>(&mut self, value: T) -> Handle<T> {
        Handle::from_idx(self.insert_boxed(Box::new(value)))
    }

    /// The id the next component put in gets: one that keeps its own is told it before.
    pub fn next_id(&self) -> Idx<()> {
        self.arena.next_idx().cast()
    }

    /// The part of `insert` that is the same for every type: one copy, not one a component.
    #[inline(never)]
    fn insert_boxed(&mut self, value: Box<dyn Any>) -> Idx<Entry<C>> {
        self.arena.insert(Entry { value: Some(value), removed: false, deferred: VecDeque::new(), lent: None })
    }

    /// Inserts a component that needs its own handle to be made (a component that hands
    /// `self.handle()` to the callbacks it starts).
    pub fn insert_with<T: 'static>(&mut self, make: impl FnOnce(Handle<T>) -> T) -> Handle<T> {
        let idx = self.arena.insert(Entry { value: None, removed: false, deferred: VecDeque::new(), lent: None });
        let h = Handle::from_idx(idx);
        let value = make(h);
        if let Some(e) = self.arena.get_mut(idx) {
            e.value = Some(Box::new(value));
        }
        h
    }

    /// Whether the component is alive (leased or not).
    pub fn contains<T>(&self, h: Handle<T>) -> bool {
        self.arena.get(h.idx.cast()).is_some_and(|e| !e.removed)
    }

    /// Whether the component is running now (leased out).
    pub fn is_leased<T>(&self, h: Handle<T>) -> bool {
        self.arena.get(h.idx.cast()).is_some_and(|e| e.value.is_none() && !e.removed)
    }

    #[inline(never)]
    pub fn get<T: 'static>(&self, h: Handle<T>) -> Option<&T> {
        self.find(h.idx)?.downcast_ref::<T>()
    }

    #[inline(never)]
    fn find(&self, id: Idx<()>) -> Option<&dyn Any> {
        let e = self.arena.get(id.cast())?;
        if e.removed {
            return None;
        }
        match (&e.value, e.lent) {
            (Some(v), _) => Some(&**v),
            // SAFETY: a lent pointer is the lender's `&mut`, which `lend` holds borrowed
            // until it takes the pointer back; the store hands out one reference at a time.
            (None, Some(p)) => Some(unsafe { &*p }),
            (None, None) => None,
        }
    }

    pub fn get_mut<T: 'static>(&mut self, h: Handle<T>) -> Option<&mut T> {
        let e = self.arena.get_mut(h.idx.cast())?;
        if e.removed {
            return None;
        }
        match (&mut e.value, e.lent) {
            (Some(v), _) => v.downcast_mut::<T>(),
            // SAFETY: as in get(); the `&mut self` of this call keeps the store from handing
            // out another while it lives.
            (None, Some(p)) => unsafe { (*p).downcast_mut::<T>() },
            (None, None) => None,
        }
    }

    /// Removes the component; a leased one is dropped when its lease ends. Returns
    /// whether it was there.
    pub fn remove<T>(&mut self, h: Handle<T>) -> bool {
        let idx: Idx<Entry<C>> = h.idx.cast();
        match self.arena.get_mut(idx) {
            None => false,
            Some(e) if e.removed => false,
            Some(e) if e.value.is_none() => {
                e.removed = true;
                e.deferred.clear();
                true
            }
            Some(_) => {
                self.arena.remove(idx);
                true
            }
        }
    }

    /// Every live component's handle, untyped (for the inspector and teardown).
    pub fn ids(&self) -> Vec<Idx<()>> {
        self.arena.iter().filter(|(_, e)| !e.removed).map(|(i, _)| i.cast()).collect()
    }
}

/// A typed reference to a component in an `Entities` store. `Copy`, 8 bytes.
pub struct Handle<T> {
    idx: Idx<()>,
    _t: PhantomData<fn() -> T>,
}

/// Names no component.
impl<T> Default for Handle<T> {
    fn default() -> Self {
        Handle { idx: Idx::NONE, _t: PhantomData }
    }
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Handle<T> {}
impl<T> PartialEq for Handle<T> {
    fn eq(&self, o: &Self) -> bool {
        self.idx == o.idx
    }
}
impl<T> Eq for Handle<T> {}
impl<T> core::hash::Hash for Handle<T> {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.idx.hash(h)
    }
}
impl<T> core::fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Handle({:?})", self.idx)
    }
}

impl<T: 'static> Handle<T> {
    fn from_idx<E>(idx: Idx<E>) -> Self {
        Handle { idx: idx.cast(), _t: PhantomData }
    }

    /// The untyped id, for tables keyed by component.
    pub fn id(self) -> Idx<()> {
        self.idx
    }

    /// A handle from an untyped id: what a component that kept its own id (D66) lends
    /// itself by. One of another type reaches nothing (every use downcasts).
    pub fn from_id(id: Idx<()>) -> Self {
        Handle { idx: id, _t: PhantomData }
    }

    /// Runs `f` on the component. If it is running now, `f` is queued and runs when that
    /// call returns (D13); if it is gone, `f` is dropped.
    #[track_caller]
    pub fn update<C: EntityHost>(self, cx: &mut C, f: impl FnOnce(&mut T, &mut C) + 'static) -> Updated {
        // (also reached while lent, as its holder's handler runs: D65)
        if let Some(mut t) = take(self, cx) {
            f(t.get(), cx);
            give(self, cx, t);
            return Updated::Ran;
        }
        // (made before it is known to be running, not gone: one call at each site instead of two)
        defer(
            cx,
            self.idx,
            Box::new(move |cx: &mut C| {
                self.update(cx, f);
            }),
            #[cfg(debug_assertions)]
            core::panic::Location::caller(),
        )
    }

    /// Runs `f` on the component now and returns what it returns; `None`, without
    /// running it, when the component is gone or running.
    pub fn try_update<C: EntityHost, R>(self, cx: &mut C, f: impl FnOnce(&mut T, &mut C) -> R) -> Option<R> {
        let mut t = take(self, cx)?;
        let r = f(t.get(), cx);
        give(self, cx, t);
        Some(r)
    }

    /// [`Handle::try_update`] with `f` behind a reference: the lease, written once for the
    /// component type rather than once for every closure. What generated code uses where a
    /// site is common and small -- a property handed to a child, a geometry check -- and
    /// measured smaller (OPTIMIZATIONS row 55, D88). False when it is gone or running.
    #[inline(never)]
    pub fn update_dyn<C: EntityHost>(self, cx: &mut C, f: &mut dyn FnMut(&mut T, &mut C)) -> bool {
        let Some(mut t) = take(self, cx) else { return false };
        f(t.get(), cx);
        give(self, cx, t);
        true
    }

    /// Lends `value` -- this component, which is running (leased) and has handed itself
    /// to its holder with a signal -- to the store while `f` runs (D65): any update or read
    /// of this handle meanwhile reaches it. `value` stays borrowed for the whole call, so
    /// nothing else touches it through the reference it came from. A handle that is not
    /// leased, or is gone, lends nothing: `f` just runs.
    pub fn lend<C: EntityHost, R>(self, cx: &mut C, value: &mut T, f: impl FnOnce(&mut C) -> R) -> R {
        let idx: Idx<Entry<C>> = self.idx.cast();
        let p: *mut dyn Any = value as *mut T;
        let was = match cx.entities().arena.get_mut(idx) {
            Some(e) if !e.removed && e.value.is_none() => Some(e.lent.replace(p)),
            _ => None,
        };
        let r = f(cx);
        if let Some(was) = was
            && let Some(e) = cx.entities().arena.get_mut(idx)
        {
            e.lent = was;
        }
        r
    }

    /// Reads the component (not while it is running: `None` then, or when gone).
    pub fn read<C: EntityHost>(self, cx: &C) -> Option<&T> {
        cx.entities_ref().get(self)
    }

    /// Removes the component (after its running call returns, if it is running).
    pub fn remove<C: EntityHost>(self, cx: &mut C) -> bool {
        cx.entities().remove(self)
    }

    pub fn is_alive<C: EntityHost>(self, cx: &C) -> bool {
        cx.entities_ref().contains(self)
    }
}

/// [`Handle::lend`] for a component known only as `&mut dyn Any` and its id: a running
/// component a walk carries down its path (D66). Lends nothing when the id names no leased
/// component.
pub fn lend_any<C: EntityHost, R>(cx: &mut C, id: Idx<()>, value: &mut dyn Any, f: impl FnOnce(&mut C) -> R) -> R {
    let idx: Idx<Entry<C>> = id.cast();
    let p: *mut dyn Any = value;
    let was = match cx.entities().arena.get_mut(idx) {
        Some(e) if !e.removed && e.value.is_none() => Some(e.lent.replace(p)),
        _ => None,
    };
    let r = f(cx);
    if let Some(was) = was
        && let Some(e) = cx.entities().arena.get_mut(idx)
    {
        e.lent = was;
    }
    r
}

/// Notes an update of a running component for when its call returns; drops it when the
/// component is gone.
#[inline(never)]
fn defer<C: EntityHost>(cx: &mut C, id: Idx<()>, f: Deferred<C>, #[cfg(debug_assertions)] at: &'static core::panic::Location<'static>) -> Updated {
    let ents = cx.entities();
    match ents.arena.get_mut(id.cast()) {
        Some(e) if !e.removed && e.value.is_none() => e.deferred.push_back(f),
        _ => return Updated::Gone,
    }
    #[cfg(debug_assertions)]
    if ents.reentry_seen.insert((at.file(), at.line(), at.column())) {
        crate::log::warning(
            "rdil",
            &crate::text::Text::new()
                .s("a component was updated while it was running; the update runs after it returns (")
                .s(at.file())
                .s(":")
                .u(at.line() as u64)
                .s(")")
                .into_string(),
        );
    }
    Updated::Deferred
}

/// A component out of the store while something runs on it. Typed as soon as it is out, so
/// that the code at each use is the use alone: the rest is [`take`]'s and [`give`]'s, one
/// copy a component type.
enum Taken<T> {
    Leased(Box<T>),
    /// D65: taken out of the entry while it is used, so a reach back to the component from
    /// inside finds it running, as a lease would.
    Lent(*mut T),
}

impl<T> Taken<T> {
    fn get(&mut self) -> &mut T {
        match self {
            Taken::Leased(b) => b,
            // SAFETY: the pointer is the `&mut T` that `Handle::lend` holds borrowed for as
            // long as it is in the entry; take() took it out, so this is the only way to
            // the component until give() puts it back.
            Taken::Lent(p) => unsafe { &mut **p },
        }
    }
}

/// Takes the component out; None when it is gone, or running and not lent.
#[inline(never)]
fn take<T: 'static, C: EntityHost>(h: Handle<T>, cx: &mut C) -> Option<Taken<T>> {
    match take_out(cx, h.idx, core::any::TypeId::of::<T>())? {
        Ok(v) => Some(Taken::Leased(v.downcast::<T>().ok()?)),
        // SAFETY: as in Taken::get(): the pointer is the lender's borrowed `&mut`.
        Err(p) => Some(Taken::Lent(unsafe { (*p).downcast_mut::<T>() }?)),
    }
}

/// What every type's [`take`] does the same: the component leased, or the pointer it is
/// lent by. Nothing is taken out for a handle of another type.
#[inline(never)]
fn take_out<C: EntityHost>(cx: &mut C, id: Idx<()>, of: core::any::TypeId) -> Option<Result<Box<dyn Any>, *mut dyn Any>> {
    let e = cx.entities().arena.get_mut(id.cast())?;
    if e.removed {
        return None;
    }
    if e.value.is_some() {
        return e.value.take_if(|v| (**v).type_id() == of).map(Ok);
    }
    // SAFETY: as in Taken::get(); only its type is asked for.
    e.lent.take_if(|p| unsafe { (**p).type_id() } == of).map(Err)
}

/// Puts it back (or drops it, if it was removed meanwhile), then runs what was queued for
/// it while it ran.
#[inline(never)]
fn give<T: 'static, C: EntityHost>(h: Handle<T>, cx: &mut C, t: Taken<T>) {
    match t {
        Taken::Leased(b) => put_back(cx, h.idx, b),
        Taken::Lent(p) => {
            if let Some(e) = cx.entities().arena.get_mut(h.idx.cast()) {
                e.lent = Some(p);
            }
        }
    }
}

#[inline(never)]
fn put_back<C: EntityHost>(cx: &mut C, id: Idx<()>, b: Box<dyn Any>) {
    let idx: Idx<Entry<C>> = id.cast();
    let ents = cx.entities();
    match ents.arena.get_mut(idx) {
        Some(e) if e.removed => {
            ents.arena.remove(idx);
            return;
        }
        Some(e) => e.value = Some(b),
        None => return,
    }
    // what arrived while it ran, in order
    while let Some(d) = cx.entities().arena.get_mut(idx).and_then(|e| e.deferred.pop_front()) {
        d(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Cx {
        ents: Entities<Cx>,
        log: Vec<&'static str>,
    }
    impl EntityHost for Cx {
        fn entities(&mut self) -> &mut Entities<Self> {
            &mut self.ents
        }
        fn entities_ref(&self) -> &Entities<Self> {
            &self.ents
        }
    }
    fn cx() -> Cx {
        Cx { ents: Entities::new(), log: Vec::new() }
    }

    struct Counter {
        n: i32,
        me: Handle<Counter>,
    }

    #[test]
    fn update_and_read() {
        let mut cx = cx();
        let h = cx.ents.insert_with(|me| Counter { n: 1, me });
        assert_eq!(h.update(&mut cx, |c, _| c.n += 1), Updated::Ran);
        assert_eq!(h.read(&cx).unwrap().n, 2);
        assert_eq!(h.read(&cx).unwrap().me, h, "insert_with hands the component its own handle");
        assert_eq!(h.try_update(&mut cx, |c, _| c.n * 10), Some(20));
    }

    #[test]
    fn gone_handle_reaches_nothing() {
        let mut cx = cx();
        let h = cx.ents.insert(Counter { n: 0, me: Handle::from_idx(Idx::<()>::NONE) });
        assert!(h.remove(&mut cx));
        assert!(!h.remove(&mut cx));
        assert_eq!(h.update(&mut cx, |c, _| c.n = 9), Updated::Gone);
        assert!(h.read(&cx).is_none());
        let h2 = cx.ents.insert(Counter { n: 5, me: Handle::from_idx(Idx::<()>::NONE) });
        assert_ne!(h, h2);
        assert!(h.read(&cx).is_none(), "a reused slot does not answer the old handle");
    }

    #[test]
    fn reentry_runs_after_the_lease_in_order() {
        let mut cx = cx();
        let a = cx.ents.insert(Counter { n: 0, me: Handle::from_idx(Idx::<()>::NONE) });
        a.update(&mut cx, move |c, cx| {
            c.n = 1;
            cx.log.push("outer start");
            assert!(cx.ents.is_leased(a));
            assert_eq!(a.update(cx, |c, cx| {
                assert_eq!(c.n, 2, "runs after the outer call finished");
                c.n = 3;
                cx.log.push("first re-entry");
            }), Updated::Deferred);
            assert_eq!(a.try_update(cx, |c, _| c.n), None, "try_update does not queue");
            a.update(cx, |c, cx| {
                c.n += 10;
                cx.log.push("second re-entry");
            });
            c.n = 2;
            cx.log.push("outer end");
        });
        assert_eq!(cx.log, ["outer start", "outer end", "first re-entry", "second re-entry"]);
        assert_eq!(a.read(&cx).unwrap().n, 13);
    }

    #[test]
    fn nested_update_of_another_component_is_direct() {
        let mut cx = cx();
        let a = cx.ents.insert(Counter { n: 0, me: Handle::from_idx(Idx::<()>::NONE) });
        let b = cx.ents.insert(Counter { n: 0, me: Handle::from_idx(Idx::<()>::NONE) });
        a.update(&mut cx, move |ca, cx| {
            assert_eq!(b.update(cx, |cb, _| cb.n = 7), Updated::Ran);
            ca.n = b.read(cx).unwrap().n + 1;
        });
        assert_eq!(a.read(&cx).unwrap().n, 8);
    }

    #[test]
    fn removed_while_leased_is_dropped_after() {
        use std::rc::Rc;
        struct Dropper(Rc<std::cell::Cell<bool>>);
        impl Drop for Dropper {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let flag = Rc::new(std::cell::Cell::new(false));
        let mut cx = cx();
        let d = cx.ents.insert(Dropper(flag.clone()));
        let f2 = flag.clone();
        d.update(&mut cx, move |_, cx| {
            assert!(d.remove(cx));
            assert!(!d.is_alive(cx));
            assert!(!f2.get(), "not dropped while it runs");
            assert_eq!(d.update(cx, |_, _| panic!("never runs")), Updated::Gone);
        });
        assert!(flag.get(), "dropped once the lease ended");
        assert!(cx.ents.is_empty());
    }

    // D65: a running component lent to the store is reached at once by an update or a
    // read of its handle, at any depth; a reach back from inside that finds it running.
    #[test]
    fn a_lent_component_is_reached_at_once() {
        let mut cx = Cx { ents: Entities::new(), log: Vec::new() };
        let h = cx.ents.insert(7i32);
        h.update(&mut cx, move |v, cx| {
            // running: not reachable
            assert!(h.try_update(cx, |_, _| ()).is_none());
            h.lend(cx, v, |cx| {
                assert_eq!(h.read(cx).copied(), Some(7));
                assert_eq!(h.try_update(cx, |v, cx| {
                    *v += 1;
                    // the one reference out: a reach back finds it running
                    assert!(h.try_update(cx, |_, _| ()).is_none());
                    *v
                }), Some(8));
                assert_eq!(h.update(cx, |v, _| *v += 1), Updated::Ran);
            });
            assert_eq!(*v, 9, "the lender sees what was done through the store");
            // lent no more
            assert!(h.try_update(cx, |_, _| ()).is_none());
        });
        assert_eq!(h.read(&cx).copied(), Some(9));
    }
}
