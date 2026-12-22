//! A map kept as a sorted list: what a map of tens or hundreds of rows should be. std's
//! trees and hash tables are fast at millions, and bring several kilobytes of code for each
//! pair of types they are used with.

use core::borrow::Borrow;

/// Takes every `x` out of `v`, keeping the order: `v.retain(|&k| k != x)`, but one copy for
/// each element type, where each closure written out is a `retain` of its own (two dozen of
/// them in rdil-ui; the size work after R12).
#[inline(never)]
pub fn remove_all<T: Copy + PartialEq>(v: &mut Vec<T>, x: T) {
    v.retain(|&k| k != x);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VecMap<K, V>(Vec<(K, V)>);

impl<K, V> Default for VecMap<K, V> {
    fn default() -> Self {
        VecMap(Vec::new())
    }
}

impl<K: Ord, V> VecMap<K, V> {
    pub const fn new() -> Self {
        VecMap(Vec::new())
    }

    fn place<Q: Ord + ?Sized>(&self, k: &Q) -> Result<usize, usize>
    where
        K: Borrow<Q>,
    {
        self.0.binary_search_by(|r| r.0.borrow().cmp(k))
    }

    pub fn get<Q: Ord + ?Sized>(&self, k: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.place(k).ok().map(|i| &self.0[i].1)
    }

    pub fn get_mut<Q: Ord + ?Sized>(&mut self, k: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        self.place(k).ok().map(|i| &mut self.0[i].1)
    }

    /// Puts `v` there and gives back what was.
    pub fn insert(&mut self, k: K, v: V) -> Option<V> {
        match self.place(&k) {
            Ok(i) => Some(core::mem::replace(&mut self.0[i].1, v)),
            Err(i) => {
                self.0.insert(i, (k, v));
                None
            }
        }
    }

    pub fn remove<Q: Ord + ?Sized>(&mut self, k: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        self.place(k).ok().map(|i| self.0.remove(i).1)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// In the keys' order.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.0.iter().map(|r| (&r.0, &r.1))
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.0.iter().map(|r| &r.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorted_and_found() {
        let mut m: VecMap<Vec<u8>, i32> = VecMap::new();
        for (k, v) in [("pear", 3), ("apple", 1), ("fig", 2)] {
            assert_eq!(m.insert(k.as_bytes().to_vec(), v), None);
        }
        assert_eq!(m.insert(b"fig".to_vec(), 20), Some(2));
        assert_eq!(m.get(b"fig".as_slice()), Some(&20));
        assert_eq!(m.iter().map(|r| *r.1).collect::<Vec<_>>(), [1, 20, 3]);
        assert_eq!((m.remove(b"apple".as_slice()), m.remove(b"apple".as_slice()), m.len()), (Some(1), None, 2));
    }
}
