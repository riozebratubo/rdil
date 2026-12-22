//! What an app does not use is not in it.
//!
//! DIL leaves a class out of the binary by never constructing it: nothing then refers to
//! its virtual functions, and the linker drops them. rdil's items are one enum and its side
//! tables, so every kind's code is in reach of a `match`. This gives the optimizer the same
//! knowledge another way.
//!
//! Each optional kind has one [`Used`]: a flag its constructor sets and nothing else does,
//! and nothing ever clears. What holds the kind ([`Store`], rdil-ui's side maps) answers
//! "none" while the flag is off. In a release build (one link-time optimization over
//! everything) an app that never makes the kind never reaches the constructor, so it is
//! dropped, so nothing sets the flag, so the flag is the constant `false` -- and all that
//! stood behind it goes, wherever it was inlined. An app that does make one pays a load and
//! a branch, and skips the lookup until the first is made.
//!
//! Two rules keep it true. Only the constructor calls [`Used::set`]; and code that is always
//! there asks [`Used::on`] (or a store that does) before it calls into the kind.
//! `tools/size/reach.py <lib> into <kind>` shows the doors still open.

use crate::arena::{Arena, Idx};
use core::mem::ManuallyDrop;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

/// Whether the app has made one of something yet.
#[derive(Debug)]
pub struct Used(AtomicBool);

impl Used {
    pub const fn new() -> Used {
        Used(AtomicBool::new(false))
    }

    #[inline(always)]
    pub fn on(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// The constructor's, and only the constructor's.
    #[inline(always)]
    pub fn set(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Default for Used {
    fn default() -> Used {
        Used::new()
    }
}

/// A function one side sets as the program starts and the other calls when it needs to: a
/// host's clipboard, its pickers. Kept in a `static` of its own that is only ever stored to
/// and loaded from, so in an app where nothing calls it the store is of a value nobody reads,
/// and it goes, and the host's whole service with it. `F` is a `fn` pointer type.
#[derive(Debug)]
pub struct Late<F>(AtomicPtr<()>, core::marker::PhantomData<F>);

impl<F: Copy + Send + Sync + 'static> Late<F> {
    const FITS: () = assert!(size_of::<F>() == size_of::<*mut ()>() && align_of::<F>() == align_of::<*mut ()>());

    pub const fn new() -> Late<F> {
        Late(AtomicPtr::new(core::ptr::null_mut()), core::marker::PhantomData)
    }

    pub fn set(&self, f: F) {
        let () = Self::FITS;
        // SAFETY: the same size and alignment (FITS); the bits are only ever made an F again.
        let p: *mut () = unsafe { core::mem::transmute_copy(&f) };
        self.0.store(p, Ordering::Release);
    }

    #[inline(always)]
    pub fn get(&self) -> Option<F> {
        let p = self.0.load(Ordering::Acquire);
        // SAFETY: not null, so it is the bits of an F that set() stored.
        (!p.is_null()).then(|| unsafe { core::mem::transmute_copy(&p) })
    }
}

impl<F: Copy + Send + Sync + 'static> Default for Late<F> {
    fn default() -> Late<F> {
        Late::new()
    }
}

/// A payload only some apps have.
pub trait Optional: Sized + 'static {
    fn used() -> &'static Used;
}

/// `optional!(ListView, TableView);`: each with a flag of its own.
#[macro_export]
macro_rules! optional {
    ($($t:ty),+ $(,)?) => {$(
        impl $crate::used::Optional for $t {
            #[inline(always)]
            fn used() -> &'static $crate::used::Used {
                static USED: $crate::used::Used = $crate::used::Used::new();
                &USED
            }
        }
    )+};
}

/// A container that is taken apart only when its kind was ever made: a plain field's drop
/// would keep the payload's drop code in every app.
#[derive(Debug)]
pub struct Parted<C, T: Optional> {
    c: ManuallyDrop<C>,
    _t: core::marker::PhantomData<fn() -> T>,
}

impl<C, T: Optional> Parted<C, T> {
    pub const fn new(c: C) -> Self {
        Parted { c: ManuallyDrop::new(c), _t: core::marker::PhantomData }
    }

    /// The container, to read: None until the kind is used.
    #[inline(always)]
    pub fn get(&self) -> Option<&C> {
        T::used().on().then_some(&*self.c)
    }

    #[inline(always)]
    pub fn get_mut(&mut self) -> Option<&mut C> {
        T::used().on().then_some(&mut *self.c)
    }

    /// The container, to put the first one in: what makes the kind used.
    #[inline(always)]
    pub fn make(&mut self) -> &mut C {
        T::used().set();
        &mut self.c
    }
}

impl<C, T: Optional> Drop for Parted<C, T> {
    fn drop(&mut self) {
        if T::used().on() {
            // SAFETY: dropped once, here, and not touched again: `c` is private and `self`
            // is going. With the flag off nothing was ever put in it (make() sets it).
            unsafe { ManuallyDrop::drop(&mut self.c) }
        }
    }
}

/// An [`Arena`] of an optional kind.
#[derive(Debug)]
pub struct Store<T: Optional>(Parted<Arena<T>, T>);

impl<T: Optional> Default for Store<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Optional> Store<T> {
    pub fn new() -> Self {
        Store(Parted::new(Arena::new()))
    }

    pub fn insert(&mut self, v: T) -> Idx<T> {
        self.0.make().insert(v)
    }

    #[inline(always)]
    pub fn remove(&mut self, i: Idx<T>) -> Option<T> {
        self.0.get_mut()?.remove(i)
    }

    #[inline(always)]
    pub fn get(&self, i: Idx<T>) -> Option<&T> {
        self.0.get()?.get(i)
    }

    #[inline(always)]
    pub fn get_mut(&mut self, i: Idx<T>) -> Option<&mut T> {
        self.0.get_mut()?.get_mut(i)
    }

    #[inline(always)]
    pub fn contains(&self, i: Idx<T>) -> bool {
        self.get(i).is_some()
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.0.get().map_or(0, |a| a.len())
    }

    #[inline(always)]
    pub fn iter(&self) -> impl Iterator<Item = (Idx<T>, &T)> {
        self.0.get().into_iter().flat_map(|a| a.iter())
    }

    #[inline(always)]
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Idx<T>, &mut T)> {
        self.0.get_mut().into_iter().flat_map(|a| a.iter_mut())
    }
}

/// `store[i]`, as an arena's: the caller holds an index, so one was made.
impl<T: Optional> core::ops::Index<Idx<T>> for Store<T> {
    type Output = T;
    #[inline(always)]
    fn index(&self, i: Idx<T>) -> &T {
        match self.get(i) {
            Some(v) => v,
            None => gone(),
        }
    }
}

impl<T: Optional> core::ops::IndexMut<Idx<T>> for Store<T> {
    #[inline(always)]
    fn index_mut(&mut self, i: Idx<T>) -> &mut T {
        match self.get_mut(i) {
            Some(v) => v,
            None => gone(),
        }
    }
}

#[cold]
#[inline(never)]
fn gone() -> ! {
    panic!("a payload that is gone, or of a kind never made")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    struct Never(#[allow(dead_code)] Rc<()>);
    struct Made(Rc<()>);
    optional!(Never, Made);

    #[test]
    fn late() {
        static TWICE: Late<fn(&i32) -> i32> = Late::new();
        assert!(TWICE.get().is_none());
        TWICE.set(|n| n * 2);
        assert_eq!(TWICE.get().map(|f| f(&21)), Some(42));
    }

    #[test]
    fn nothing_until_one_is_made() {
        let mut s: Store<Never> = Store::new();
        assert!(s.is_empty() && s.get(Idx::NONE).is_none() && s.remove(Idx::NONE).is_none() && s.iter().next().is_none());
        assert!(!Never::used().on());
    }

    #[test]
    fn made_kept_and_dropped() {
        let rc = Rc::new(());
        let mut s: Store<Made> = Store::new();
        let a = s.insert(Made(rc.clone()));
        let b = s.insert(Made(rc.clone()));
        assert!(Made::used().on());
        assert_eq!((s.len(), Rc::strong_count(&rc)), (2, 3));
        assert!(Rc::ptr_eq(&s[a].0, &rc));
        drop(s.remove(a));
        assert!(s.get(a).is_none() && s.contains(b));
        drop(s);
        assert_eq!(Rc::strong_count(&rc), 1);
    }
}
