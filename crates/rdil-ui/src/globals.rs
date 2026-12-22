//! The `global`s of a context (D31): where they live, and the part of their generated code
//! that is the same for every property -- when a computed one is worked out again, and what
//! a change does. One copy of it here, for the hundreds of properties a style has.

use crate::cx::Cx;
use std::any::{Any, TypeId};
use std::cell::{Cell, OnceCell, RefCell};

/// A `global` a .dil declares, as rdilc writes it: one per [`Cx`] (D31). Its values are in
/// cells, so reading one borrows nothing.
pub trait Global: 'static {
    /// As the .dil's initial values say. The context is there for an initial value that
    /// asks the platform (DIL runs those at static initialization).
    fn new(cx: &Cx) -> Self;
}

/// The context's globals, each made the first time something asks for it. They never move
/// or go, so one is lent for as long as the context is.
#[derive(Default)]
pub(crate) struct Globals(OnceCell<Box<Kept>>);

struct Kept {
    key: TypeId,
    value: Box<dyn Any>,
    next: Globals,
}

impl Globals {
    fn find(&self, key: TypeId) -> Result<&dyn Any, &Globals> {
        let mut at = self;
        while let Some(k) = at.0.get() {
            if k.key == key {
                return Ok(&*k.value);
            }
            at = &k.next;
        }
        Err(at)
    }
}

#[inline(never)]
fn find_or_make(cx: &Cx, key: TypeId, make: fn(&Cx) -> Box<dyn Any>) -> &dyn Any {
    if let Ok(g) = cx.globals.find(key) {
        return g;
    }
    // Made with no place taken yet: an initial value may ask the platform, or another
    // global (a style's `menuCascade: platformMenuCascade()`).
    let value = make(cx);
    match cx.globals.find(key) {
        Ok(g) => g,
        Err(end) => &*end.0.get_or_init(|| Box::new(Kept { key, value, next: Globals::default() })).value,
    }
}

impl Cx {
    /// The context's `T`, made first if nothing asked for it yet.
    #[inline(never)]
    pub fn global<T: Global>(&self) -> &T {
        match find_or_make(self, TypeId::of::<T>(), |cx| Box::new(T::new(cx))).downcast_ref() {
            Some(g) => g,
            None => unreachable!("a global is kept under its own type"),
        }
    }

    /// A global's settable property changed: what reads globals looks again.
    #[inline(never)]
    pub fn global_moved(&mut self) {
        self.bump_globals_epoch();
        self.tree.want_next_frame();
    }
}

/// One property of a global beside its value.
#[derive(Debug, Default)]
pub struct GlobalProp {
    /// bumped on every real change; a component compares it once a frame
    ver: Cell<u32>,
    // ---- a computed one's ----
    /// Cx::globals_epoch() when last looked at
    epoch: Cell<u32>,
    /// The versions of what it reads, added up. Each only goes up, so the sum is the same
    /// only when all of them are.
    seen: Cell<u32>,
    ready: Cell<bool>,
}

impl GlobalProp {
    pub const fn new() -> GlobalProp {
        GlobalProp { ver: Cell::new(0), epoch: Cell::new(0), seen: Cell::new(0), ready: Cell::new(false) }
    }

    pub fn version(&self) -> u32 {
        self.ver.get()
    }

    /// Nothing a global can say moved since it was worked out: as it was, without asking
    /// each input down the chain.
    #[inline(never)]
    pub fn fresh(&self, cx: &Cx) -> bool {
        let ep = cx.globals_epoch();
        (self.epoch.replace(ep) == ep) && self.ready.get()
    }

    /// What it reads (the sum of their versions) is as it was.
    #[inline(never)]
    pub fn same(&self, seen: u32) -> bool {
        (self.seen.replace(seen) == seen) && self.ready.get()
    }

    /// A computed value: the first is no change.
    pub fn put<T: PartialEq + Copy>(&self, at: &Cell<T>, v: T) {
        let was = self.ready.replace(true);
        if !(was && at.get() == v) {
            at.set(v);
            self.bump(was);
        }
    }

    pub fn put_ref<T: PartialEq>(&self, at: &RefCell<T>, v: T) {
        let was = self.ready.replace(true);
        if !(was && *at.borrow() == v) {
            at.replace(v);
            self.bump(was);
        }
    }

    /// A settable one; whether it changed.
    pub fn set<T: PartialEq + Copy>(&self, at: &Cell<T>, v: T) -> bool {
        let moved = at.get() != v;
        if moved {
            at.set(v);
            self.bump(true);
        }
        moved
    }

    pub fn set_ref<T: PartialEq>(&self, at: &RefCell<T>, v: T) -> bool {
        let moved = *at.borrow() != v;
        if moved {
            at.replace(v);
            self.bump(true);
        }
        moved
    }

    fn bump(&self, moved: bool) {
        if moved {
            self.ver.set(self.ver.get().wrapping_add(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct A(i32);
    struct B(i32);
    impl Global for A {
        fn new(cx: &Cx) -> A {
            A(cx.global::<B>().0 + 1) // asks for another while it is made
        }
    }
    impl Global for B {
        fn new(_: &Cx) -> B {
            B(41)
        }
    }

    #[test]
    fn made_once_and_kept() {
        let cx = Cx::manual();
        let a = cx.global::<A>();
        let b = cx.global::<B>();
        assert_eq!((a.0, b.0), (42, 41));
        assert!(std::ptr::eq(a, cx.global::<A>()) && std::ptr::eq(b, cx.global::<B>()));
    }

    #[test]
    fn a_computed_one_is_worked_out_when_its_inputs_move() {
        let cx = Cx::manual();
        let (p, at) = (GlobalProp::new(), Cell::new(0));
        assert!(!p.fresh(&cx) && !p.same(0));
        p.put(&at, 5);
        assert_eq!((at.get(), p.version()), (5, 0)); // the first value is no change
        assert!(p.fresh(&cx));
        cx.bump_globals_epoch();
        assert!(!p.fresh(&cx) && p.same(0) && p.fresh(&cx));
        cx.bump_globals_epoch();
        assert!(!p.fresh(&cx) && !p.same(1));
        p.put(&at, 5);
        assert_eq!(p.version(), 0);
        p.put(&at, 6);
        assert_eq!((at.get(), p.version()), (6, 1));
        assert!(p.set(&at, 7) && !p.set(&at, 7));
        assert_eq!(p.version(), 2);
    }
}
