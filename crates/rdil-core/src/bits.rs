//! Dirty masks, as dilc's generated code uses them (DIL's `dil::Bits<NW>`).
//!
//! rdilc works out, for every property, the transitive set of bindings a write to it can
//! change, and emits it as a constant mask. A write is then `dirty.or_mask(&MASK)` (one OR
//! per word) and the flush re-evaluates only the bits that are set, in order.
//!
//! Masks come dense (`[u64; W]`) or sparse, in the encoding dilc emits for long binding
//! chains (DIL review 2026-11-01; OPTIMIZATIONS.md #54), read by `or_sparse`:
//!
//! - `[n, part, bits, part, bits, ...]`: only the parts with a bit set;
//! - `[DENSE, p0, p1, ...]`: every part, when that is shorter;
//! - `[RUNS, count, (first part, parts, bits) ...]`: runs of equal parts.
//!
//! A part is 16 bits, a quarter of a word (dilc's are whole words): a property's mask has a few
//! bits here and there, and in words it was mostly zeros -- 125 KB of an app (DECISIONS D94).

/// `W` 64-bit words of bits, plus `maybe`, which is false only when no bit is set, so a
/// clean set answers without reading its words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bits<const W: usize> {
    words: [u64; W],
    maybe: bool,
}

impl<const W: usize> Default for Bits<W> {
    fn default() -> Self {
        Self::new()
    }
}

/// First of a sparse mask that lists every part.
pub const DENSE: u16 = !0;
/// First of a sparse mask made of runs of equal parts.
pub const RUNS: u16 = !0 - 1;

#[inline(always)]
fn or_part(words: &mut [u64], part: usize, bits: u16) {
    words[part >> 2] |= u64::from(bits) << ((part & 3) * 16);
}

/// [`Bits::or_sparse`] for a set of any size: one copy.
#[inline(never)]
fn or_sparse(words: &mut [u64], m: &[u16]) {
    let Some((&form, rest)) = m.split_first() else { return };
    match form {
        DENSE => {
            for (part, &bits) in rest.iter().enumerate().take(words.len() * 4) {
                or_part(words, part, bits);
            }
        }
        RUNS => {
            for run in rest[1..].chunks_exact(3).take(rest[0] as usize) {
                for part in run[0]..run[0] + run[1] {
                    or_part(words, part as usize, run[2]);
                }
            }
        }
        n => {
            for one in rest.chunks_exact(2).take(n as usize) {
                or_part(words, one[0] as usize, one[1]);
            }
        }
    }
}

impl<const W: usize> Bits<W> {
    pub const fn new() -> Self {
        Bits { words: [0; W], maybe: false }
    }

    /// How many bits the set holds.
    pub const BITS: usize = W * 64;

    pub fn set_all(&mut self) {
        self.words = [!0; W];
        self.maybe = W > 0;
    }

    pub fn clear(&mut self) {
        self.words = [0; W];
        self.maybe = false;
    }

    #[inline]
    pub fn or_mask(&mut self, m: &[u64; W]) {
        for (w, m) in self.words.iter_mut().zip(m) {
            *w |= *m;
        }
        self.maybe = true;
    }

    /// ORs a mask in dilc's sparse encoding (see the module).
    /// (`m` may go on after the mask: several are kept one after another.)
    pub fn or_sparse(&mut self, m: &[u16]) {
        if m.is_empty() {
            return;
        }
        or_sparse(&mut self.words, m);
        self.maybe = true;
    }

    #[inline]
    pub fn test(&self, i: usize) -> bool {
        (self.words[i >> 6] >> (i & 63)) & 1 != 0
    }

    #[inline]
    pub fn set(&mut self, i: usize) {
        self.words[i >> 6] |= 1 << (i & 63);
        self.maybe = true;
    }

    #[inline]
    pub fn unset(&mut self, i: usize) {
        self.words[i >> 6] &= !(1 << (i & 63));
        self.maybe = self.words.iter().any(|w| *w != 0);
    }

    /// Whether any bit is set. Folds every word rather than stopping early: a loop with
    /// no early exit is one the compiler vectorises, and this is asked at every flush.
    #[inline]
    pub fn any(&self) -> bool {
        if !self.maybe {
            return false;
        }
        self.words.iter().fold(0, |a, w| a | w) != 0
    }

    #[inline]
    pub fn intersects(&self, m: &[u64; W]) -> bool {
        if !self.maybe {
            return false;
        }
        self.words.iter().zip(m).fold(0, |a, (w, m)| a | (w & m)) != 0
    }

    #[inline]
    pub fn intersects_both(&self, a: &[u64; W], b: &[u64; W]) -> bool {
        if !self.maybe {
            return false;
        }
        let mut acc = 0;
        for i in 0..W {
            acc |= self.words[i] & a[i] & b[i];
        }
        acc != 0
    }

    pub fn clear_mask(&mut self, m: &[u64; W]) {
        let mut acc = 0;
        for (w, m) in self.words.iter_mut().zip(m) {
            *w &= !*m;
            acc |= *w;
        }
        self.maybe = acc != 0;
    }

    /// Takes every set bit out, leaving the set empty: what a flush starts with.
    #[inline]
    pub fn take(&mut self) -> Self {
        core::mem::take(self)
    }

    /// The set bits, lowest first.
    pub fn ones(&self) -> Ones<'_, W> {
        Ones { bits: self, word: 0, cur: if W > 0 && self.maybe { self.words[0] } else { 0 } }
    }

    pub fn words(&self) -> &[u64; W] {
        &self.words
    }
}

/// Iterator over the set bits of a `Bits`, lowest first.
pub struct Ones<'a, const W: usize> {
    bits: &'a Bits<W>,
    word: usize,
    cur: u64,
}

impl<const W: usize> Iterator for Ones<'_, W> {
    type Item = usize;
    fn next(&mut self) -> Option<usize> {
        if !self.bits.maybe {
            return None;
        }
        loop {
            if self.cur != 0 {
                let b = self.cur.trailing_zeros() as usize;
                self.cur &= self.cur - 1;
                return Some(self.word * 64 + b);
            }
            self.word += 1;
            if self.word >= W {
                return None;
            }
            self.cur = self.bits.words[self.word];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn or_set_test_any() {
        let mut b = Bits::<2>::new();
        assert!(!b.any());
        b.or_mask(&[0b101, 0]);
        assert!(b.test(0) && !b.test(1) && b.test(2));
        b.set(64 + 3);
        assert!(b.test(67));
        assert!(b.any());
        assert_eq!(b.ones().collect::<Vec<_>>(), [0, 2, 67]);
    }

    #[test]
    fn take_leaves_empty() {
        let mut b = Bits::<1>::new();
        b.set(5);
        let t = b.take();
        assert!(!b.any());
        assert!(t.test(5));
    }

    #[test]
    fn clear_mask_and_maybe() {
        let mut b = Bits::<2>::new();
        b.or_mask(&[1, 2]);
        b.clear_mask(&[1, 0]);
        assert!(b.any());
        b.clear_mask(&[0, 2]);
        assert!(!b.any());
        assert_eq!(b.ones().count(), 0);
    }

    #[test]
    fn intersects() {
        let mut b = Bits::<2>::new();
        assert!(!b.intersects(&[!0, !0]));
        b.set(70);
        assert!(b.intersects(&[0, 1 << 6]));
        assert!(!b.intersects(&[!0, 0]));
        assert!(b.intersects_both(&[0, !0], &[0, 1 << 6]));
        assert!(!b.intersects_both(&[0, !0], &[!0, 0]));
    }

    #[test]
    fn sparse_listed_words() {
        let mut b = Bits::<4>::new();
        // word 1's first quarter, word 3's last; what follows the mask is another's
        b.or_sparse(&[2, 4, 0b11, 15, 1 << 15, 1, 0, 0xFFFF]);
        assert_eq!(b.words(), &[0, 0b11, 0, 1 << 63]);
    }

    #[test]
    fn sparse_dense_and_runs() {
        let mut b = Bits::<3>::new();
        b.or_sparse(&[DENSE, 1, 0, 0, 0, 2, 0, 0, 0, 4, 0, 0, 8, 9, 9]);
        assert_eq!(b.words(), &[1, 2, 4 | 8 << 48]);
        let mut r = Bits::<4>::new();
        // one run: words 1..3 all ones; then word 0 bit 0 in a second run
        r.or_sparse(&[RUNS, 2, 4, 12, !0, 0, 1, 1]);
        assert_eq!(r.words(), &[1, !0, !0, !0]);
    }

    #[test]
    fn set_all_unset() {
        let mut b = Bits::<1>::new();
        b.set_all();
        assert_eq!(b.ones().count(), 64);
        for i in 0..64 {
            b.unset(i);
        }
        assert!(!b.any());
    }
}
