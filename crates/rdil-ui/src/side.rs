//! What some items have beside what every item has, by item: the ListView of a Flickable,
//! the tip attached to a button. A sparse set -- a row number at each item's index, and the
//! rows packed -- so a lookup is two loads and there is no hashing to carry for each type
//! kept. Rows come in the order they were put in, but for the gap a removal fills with the
//! last.
//!
//! [`SideMap`] is for the kinds an app may not have at all (rdil_core::used): it answers
//! "none" until the first is made, and what stands behind it is not linked if none can be.

use crate::item::ItemId;
use rdil_core::used::{Optional, Parted};

/// By item, for what every app may have.
#[derive(Clone, Debug)]
pub struct ByItem<T> {
    /// by the item's index: the row's number and one, or 0
    at: Vec<u32>,
    rows: Vec<(ItemId, T)>,
}

impl<T> Default for ByItem<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> ByItem<T> {
    pub const fn new() -> Self {
        ByItem { at: Vec::new(), rows: Vec::new() }
    }

    fn row(&self, id: &ItemId) -> Option<usize> {
        row_of(&self.at, id)
    }

    pub fn get(&self, id: &ItemId) -> Option<&T> {
        // (the row may be an older item's that had the same index)
        self.rows.get(self.row(id)?).filter(|r| r.0 == *id).map(|r| &r.1)
    }

    pub fn get_mut(&mut self, id: &ItemId) -> Option<&mut T> {
        let i = self.row(id)?;
        self.rows.get_mut(i).filter(|r| r.0 == *id).map(|r| &mut r.1)
    }

    pub fn contains_key(&self, id: &ItemId) -> bool {
        self.get(id).is_some()
    }

    /// Puts `v` there and gives back what was.
    pub fn insert(&mut self, id: ItemId, v: T) -> Option<T> {
        match self.row(&id) {
            Some(i) => {
                let (was_id, was) = std::mem::replace(&mut self.rows[i], (id, v));
                (was_id == id).then_some(was)
            }
            None => {
                put_row(&mut self.at, &id, self.rows.len() as u32 + 1);
                self.rows.push((id, v));
                None
            }
        }
    }

    pub fn remove(&mut self, id: &ItemId) -> Option<T> {
        let i = self.row(id)?;
        if self.rows[i].0 != *id {
            return None;
        }
        put_row(&mut self.at, id, 0);
        let (_, v) = self.rows.swap_remove(i);
        if let Some(moved) = self.rows.get(i) {
            put_row(&mut self.at, &moved.0, i as u32 + 1);
        }
        Some(v)
    }

    pub fn or_insert_with(&mut self, id: ItemId, make: impl FnOnce() -> T) -> &mut T {
        if !self.contains_key(&id) {
            self.insert(id, make());
        }
        let i = self.row(&id).unwrap_or(0);
        &mut self.rows[i].1
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&ItemId, &T)> + ExactSizeIterator {
        self.rows.iter().map(|r| (&r.0, &r.1))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&ItemId, &mut T)> {
        self.rows.iter_mut().map(|r| (&r.0, &mut r.1))
    }

    pub fn keys(&self) -> impl Iterator<Item = &ItemId> {
        self.rows.iter().map(|r| &r.0)
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.rows.iter().map(|r| &r.1)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.rows.iter_mut().map(|r| &mut r.1)
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&ItemId, &mut T) -> bool) {
        self.rows.retain_mut(|r| keep(&r.0, &mut r.1));
        self.at.clear();
        for (i, r) in self.rows.iter().enumerate() {
            put_row(&mut self.at, &r.0, i as u32 + 1);
        }
    }

    pub fn clear(&mut self) {
        self.at.clear();
        self.rows.clear();
    }
}

#[inline(never)]
fn row_of(at: &[u32], id: &ItemId) -> Option<usize> {
    if id.0.is_none() {
        return None;
    }
    at.get(id.0.index()).and_then(|i| (*i as usize).checked_sub(1))
}

#[inline(never)]
fn put_row(at: &mut Vec<u32>, id: &ItemId, row: u32) {
    let i = id.0.index();
    if i >= at.len() {
        if row == 0 {
            return;
        }
        at.resize(i + 1, 0);
    }
    at[i] = row;
}

/// By item, for an optional kind.
#[derive(Debug)]
pub struct SideMap<T: Optional>(Parted<ByItem<T>, T>);

impl<T: Optional> Default for SideMap<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Optional> SideMap<T> {
    pub const fn new() -> Self {
        SideMap(Parted::new(ByItem::new()))
    }

    #[inline(always)]
    pub fn get(&self, id: &ItemId) -> Option<&T> {
        self.0.get()?.get(id)
    }

    #[inline(always)]
    pub fn get_mut(&mut self, id: &ItemId) -> Option<&mut T> {
        self.0.get_mut()?.get_mut(id)
    }

    #[inline(always)]
    pub fn contains_key(&self, id: &ItemId) -> bool {
        self.get(id).is_some()
    }

    /// What makes the kind used.
    pub fn insert(&mut self, id: ItemId, v: T) -> Option<T> {
        self.0.make().insert(id, v)
    }

    /// ...and this.
    pub fn or_insert_with(&mut self, id: ItemId, make: impl FnOnce() -> T) -> &mut T {
        self.0.make().or_insert_with(id, make)
    }

    #[inline(always)]
    pub fn remove(&mut self, id: &ItemId) -> Option<T> {
        self.0.get_mut()?.remove(id)
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.0.get().map_or(0, |m| m.len())
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline(always)]
    pub fn iter(&self) -> impl Iterator<Item = (&ItemId, &T)> {
        self.0.get().into_iter().flat_map(|m| m.iter())
    }

    #[inline(always)]
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&ItemId, &mut T)> {
        self.0.get_mut().into_iter().flat_map(|m| m.iter_mut())
    }

    #[inline(always)]
    pub fn keys(&self) -> impl Iterator<Item = &ItemId> {
        self.iter().map(|r| r.0)
    }

    #[inline(always)]
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.iter().map(|r| r.1)
    }

    #[inline(always)]
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.iter_mut().map(|r| r.1)
    }

    #[inline(always)]
    pub fn retain(&mut self, keep: impl FnMut(&ItemId, &mut T) -> bool) {
        if let Some(m) = self.0.get_mut() {
            m.retain(keep);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cx::Cx;
    use crate::container::Container;
    use crate::item::Kind;

    #[test]
    fn by_item() {
        let mut cx = Cx::manual();
        let new = |cx: &mut Cx| cx.tree.create(Kind::Item(Container::default()));
        let (a, b, c) = (new(&mut cx), new(&mut cx), new(&mut cx));
        let mut m: ByItem<i32> = ByItem::new();
        assert_eq!((m.insert(a, 1), m.insert(c, 3), m.insert(b, 2)), (None, None, None));
        assert_eq!((m.get(&a), m.get(&b), m.get(&c)), (Some(&1), Some(&2), Some(&3)));
        assert_eq!(m.insert(a, 10), Some(1));
        assert_eq!(m.remove(&a), Some(10)); // b's row moves into the gap
        assert_eq!((m.get(&a), m.get(&b), m.get(&c), m.len()), (None, Some(&2), Some(&3), 2));
        assert_eq!(m.remove(&a), None);
        *m.or_insert_with(a, || 5) += 1;
        assert_eq!(m.get(&a), Some(&6));
        m.retain(|id, _| *id != b);
        assert_eq!((m.get(&a), m.get(&b), m.get(&c)), (Some(&6), None, Some(&3)));
    }
}
