//! A generational arena: values in one `Vec`, reached by `Idx<T>`, an index plus the
//! generation of the slot when the value went in. A removed value's slot is reused, and
//! its generation moves on, so an old index no longer reaches anything (it answers
//! `None`) rather than reaching whatever took the slot.
//!
//! This is the default way rdil holds anything with links between its parts (D3): the
//! element tree, components, signals' links, timers.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use core::num::NonZeroU64;

/// An index into an `Arena<T>`. Copy, 8 bytes, typed: an `Idx<Text>` cannot be used on
/// an `Arena<Image>`.
pub struct Idx<T> {
    /// Generation high, index low: one register, one load, one store.
    /// Never zero (`NONE` has an index), so an `Option<Idx>` is 8 bytes too.
    bits: NonZeroU64,
    _t: PhantomData<fn() -> T>,
}

impl<T> Idx<T> {
    #[inline]
    const fn new(index: u32, generation: u32) -> Self {
        Self::from_bits(((generation as u64) << 32) | index as u64)
    }

    /// An index that never reaches anything (generation 0 is never given out).
    pub const NONE: Idx<T> = Idx { bits: NonZeroU64::new(u32::MAX as u64).unwrap(), _t: PhantomData };

    /// The slot number, for tables kept beside the arena.
    #[inline]
    pub fn index(self) -> usize {
        self.bits.get() as u32 as usize
    }

    #[inline]
    pub fn generation(self) -> u32 {
        (self.bits.get() >> 32) as u32
    }

    /// Whether this is `Idx::NONE`.
    #[inline]
    pub fn is_none(self) -> bool {
        self.generation() == 0
    }

    /// The same slot and generation as an index of another type: for a store that keeps
    /// typed handles over one untyped arena.
    #[inline]
    pub fn cast<U>(self) -> Idx<U> {
        Idx { bits: self.bits, _t: PhantomData }
    }

    /// Both parts as one number (generation high, index low), for a key in a map.
    #[inline]
    pub fn to_bits(self) -> u64 {
        self.bits.get()
    }

    #[inline]
    pub const fn from_bits(bits: u64) -> Self {
        match NonZeroU64::new(bits) {
            Some(bits) => Idx { bits, _t: PhantomData },
            None => Self::NONE,
        }
    }
}

impl<T> Clone for Idx<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Idx<T> {}
impl<T> PartialEq for Idx<T> {
    fn eq(&self, o: &Self) -> bool {
        self.bits == o.bits
    }
}
impl<T> Eq for Idx<T> {}
impl<T> Hash for Idx<T> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write_u64(self.to_bits());
    }
}
impl<T> Default for Idx<T> {
    fn default() -> Self {
        Self::NONE
    }
}
impl<T> fmt::Debug for Idx<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_none() { f.write_str("Idx(none)") } else { write!(f, "Idx({}v{})", self.index(), self.generation()) }
    }
}

enum Slot<T> {
    Occupied { generation: u32, value: T },
    /// `next` is the next free slot, or u32::MAX.
    Free { generation: u32, next: u32 },
}

/// Values reached by generational index. Insert and remove are O(1); removed slots are
/// reused, last freed first.
pub struct Arena<T> {
    slots: Vec<Slot<T>>,
    free: u32,
    len: u32,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Arena<T> {
    pub const fn new() -> Self {
        Arena { slots: Vec::new(), free: u32::MAX, len: 0 }
    }

    pub fn with_capacity(n: usize) -> Self {
        Arena { slots: Vec::with_capacity(n), free: u32::MAX, len: 0 }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len as usize
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Slots in use or free: the size a table indexed by `Idx::index()` needs.
    #[inline]
    pub fn capacity_used(&self) -> usize {
        self.slots.len()
    }

    /// The index the next `insert` gives.
    pub fn next_idx(&self) -> Idx<T> {
        match self.slots.get(self.free as usize) {
            Some(Slot::Free { generation, .. }) => Idx::new(self.free, *generation),
            _ => Idx::new(self.slots.len() as u32, 1),
        }
    }

    pub fn insert(&mut self, value: T) -> Idx<T> {
        self.len += 1;
        if self.free != u32::MAX {
            let index = self.free;
            let slot = &mut self.slots[index as usize];
            let Slot::Free { generation, next } = *slot else { unreachable!("free list holds an occupied slot") };
            self.free = next;
            *slot = Slot::Occupied { generation, value };
            return Idx::new(index, generation);
        }
        let index = u32::try_from(self.slots.len()).expect("arena full");
        assert!(index != u32::MAX, "arena full");
        self.slots.push(Slot::Occupied { generation: 1, value });
        Idx::new(index, 1)
    }

    /// Takes the value out. `None` when the index is stale or `NONE`.
    pub fn remove(&mut self, idx: Idx<T>) -> Option<T> {
        let slot = self.slots.get_mut(idx.index())?;
        match slot {
            Slot::Occupied { generation, .. } if *generation == idx.generation() => {
                // generation 0 means "none", so it is skipped when the count wraps
                let next_gen = match generation.wrapping_add(1) {
                    0 => 1,
                    g => g,
                };
                let old = core::mem::replace(slot, Slot::Free { generation: next_gen, next: self.free });
                self.free = idx.index() as u32;
                self.len -= 1;
                match old {
                    Slot::Occupied { value, .. } => Some(value),
                    Slot::Free { .. } => unreachable!(),
                }
            }
            _ => None,
        }
    }

    #[inline]
    pub fn contains(&self, idx: Idx<T>) -> bool {
        self.get(idx).is_some()
    }

    #[inline]
    pub fn get(&self, idx: Idx<T>) -> Option<&T> {
        match self.slots.get(idx.index()) {
            Some(Slot::Occupied { generation, value }) if *generation == idx.generation() => Some(value),
            _ => None,
        }
    }

    #[inline]
    pub fn get_mut(&mut self, idx: Idx<T>) -> Option<&mut T> {
        match self.slots.get_mut(idx.index()) {
            Some(Slot::Occupied { generation, value }) if *generation == idx.generation() => Some(value),
            _ => None,
        }
    }

    /// Two different values at once. `None` if either is gone or both are the same.
    pub fn get2_mut(&mut self, a: Idx<T>, b: Idx<T>) -> Option<(&mut T, &mut T)> {
        if a.index() == b.index() {
            return None;
        }
        let (lo, hi, swapped) = if a.index() < b.index() { (a, b, false) } else { (b, a, true) };
        let (left, right) = self.slots.split_at_mut(hi.index());
        let x = match left.get_mut(lo.index()) {
            Some(Slot::Occupied { generation, value }) if *generation == lo.generation() => value,
            _ => return None,
        };
        let y = match right.first_mut() {
            Some(Slot::Occupied { generation, value }) if *generation == hi.generation() => value,
            _ => return None,
        };
        Some(if swapped { (y, x) } else { (x, y) })
    }

    /// Every value with its index, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (Idx<T>, &T)> {
        self.slots.iter().enumerate().filter_map(|(i, s)| match s {
            Slot::Occupied { generation, value } => {
                Some((Idx::new(i as u32, *generation), value))
            }
            Slot::Free { .. } => None,
        })
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Idx<T>, &mut T)> {
        self.slots.iter_mut().enumerate().filter_map(|(i, s)| match s {
            Slot::Occupied { generation, value } => {
                Some((Idx::new(i as u32, *generation), value))
            }
            Slot::Free { .. } => None,
        })
    }

    /// Removes everything. Indexes given out before stay stale for good: generations are
    /// kept, not reset.
    pub fn clear(&mut self) {
        let mut free = u32::MAX;
        for (i, s) in self.slots.iter_mut().enumerate().rev() {
            let generation = match s {
                Slot::Occupied { generation, .. } => match generation.wrapping_add(1) {
                    0 => 1,
                    g => g,
                },
                Slot::Free { generation, .. } => *generation,
            };
            *s = Slot::Free { generation, next: free };
            free = i as u32;
        }
        self.free = free;
        self.len = 0;
    }
}

impl<T> core::ops::Index<Idx<T>> for Arena<T> {
    type Output = T;
    /// Panics on a stale index: for code whose index is known to be live.
    #[inline]
    fn index(&self, idx: Idx<T>) -> &T {
        self.get(idx).expect("stale arena index")
    }
}

impl<T> core::ops::IndexMut<Idx<T>> for Arena<T> {
    #[inline]
    fn index_mut(&mut self, idx: Idx<T>) -> &mut T {
        self.get_mut(idx).expect("stale arena index")
    }
}

impl<T> fmt::Debug for Arena<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Arena(len {}, slots {})", self.len, self.slots.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_get_remove() {
        let mut a = Arena::new();
        let x = a.insert("x");
        let y = a.insert("y");
        assert_eq!(a.len(), 2);
        assert_eq!(a.get(x), Some(&"x"));
        assert_eq!(a[y], "y");
        assert_eq!(a.remove(x), Some("x"));
        assert_eq!(a.get(x), None, "a removed index reaches nothing");
        assert_eq!(a.remove(x), None, "and removes nothing twice");
        assert_eq!(a.len(), 1);
    }

    #[test]
    fn reused_slot_does_not_answer_old_index() {
        let mut a = Arena::new();
        let x = a.insert(1);
        a.remove(x);
        let z = a.insert(2);
        assert_eq!(z.index(), x.index(), "the slot is reused");
        assert_ne!(z, x);
        assert_eq!(a.get(x), None);
        assert_eq!(a.get(z), Some(&2));
    }

    #[test]
    fn none_reaches_nothing() {
        let mut a: Arena<i32> = Arena::new();
        a.insert(5);
        assert!(Idx::<i32>::NONE.is_none());
        assert_eq!(a.get(Idx::NONE), None);
        assert_eq!(a.remove(Idx::NONE), None);
    }

    #[test]
    fn get2_mut_both_orders_and_same() {
        let mut a = Arena::new();
        let x = a.insert(1);
        let y = a.insert(2);
        {
            let (p, q) = a.get2_mut(y, x).unwrap();
            assert_eq!((*p, *q), (2, 1));
            *p += 10;
            *q += 20;
        }
        assert_eq!((a[x], a[y]), (21, 12));
        assert!(a.get2_mut(x, x).is_none());
        a.remove(y);
        assert!(a.get2_mut(x, y).is_none());
    }

    #[test]
    fn iter_skips_free_slots() {
        let mut a = Arena::new();
        let ids: Vec<_> = (0..5).map(|i| a.insert(i)).collect();
        a.remove(ids[1]);
        a.remove(ids[3]);
        let seen: Vec<_> = a.iter().map(|(_, v)| *v).collect();
        assert_eq!(seen, [0, 2, 4]);
        for (_, v) in a.iter_mut() {
            *v *= 10;
        }
        assert_eq!(a[ids[4]], 40);
    }

    #[test]
    fn clear_keeps_old_indexes_stale() {
        let mut a = Arena::new();
        let x = a.insert(1);
        let y = a.insert(2);
        a.clear();
        assert!(a.is_empty());
        assert_eq!(a.get(x), None);
        assert_eq!(a.get(y), None);
        let z = a.insert(3);
        assert_eq!(a.get(z), Some(&3));
        assert!(z != x && z != y);
    }

    #[test]
    fn generation_skips_zero_on_wrap() {
        let mut a = Arena::new();
        let mut x = a.insert(0u8);
        // drive one slot's generation round the whole u32 range quickly by hand
        if let Slot::Occupied { generation, .. } = &mut a.slots[0] {
            *generation = u32::MAX;
        }
        x = Idx::new(x.index() as u32, u32::MAX);
        a.remove(x);
        let y = a.insert(1);
        assert_eq!(y.generation(), 1, "generation 0 is never given out");
        assert!(!y.is_none());
    }

    #[test]
    fn bits_roundtrip() {
        let mut a = Arena::new();
        let x = a.insert(());
        assert_eq!(Idx::<()>::from_bits(x.to_bits()), x);
    }
}
