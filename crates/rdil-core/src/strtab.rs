//! Static text packed for size (DECISIONS D90): a table of strings as one `&'static str` and
//! the byte offset where each ends.
//!
//! A `&[&str]` costs 16 bytes and one relocation for every string (a pointer and a length);
//! here a string costs a 4-byte end and the table one relocation. Thousands of translations or
//! names in an app are tens of KB less. Written by [`str_table!`](crate::str_table) and
//! [`str_pairs!`](crate::str_pairs), which add the strings up at compile time:
//!
//! ```
//! rdil_core::str_table!(static DAYS = ["Mon", "Tue", "Wed"]);
//! assert_eq!(DAYS.get(1), "Tue");
//! rdil_core::str_pairs!(static FR = [("Close", "Fermer"), ("Undo", "Annuler")]);
//! assert_eq!(FR.pair(1), ("Undo", "Annuler"));
//! ```

/// `N` strings, end to end in `text`; string `i` ends at byte `ends[i]`.
pub struct StrTable<const N: usize> {
    text: &'static str,
    ends: [u32; N],
}

impl<const N: usize> StrTable<N> {
    /// What [`str_table!`](crate::str_table) calls: `lens` are the strings' lengths in bytes,
    /// in order, and add up to `text`'s.
    pub const fn new(text: &'static str, lens: [usize; N]) -> Self {
        let mut ends = [0u32; N];
        let mut at = 0usize;
        let mut i = 0;
        while i < N {
            at += lens[i];
            ends[i] = at as u32;
            i += 1;
        }
        assert!(at == text.len() && at <= u32::MAX as usize, "a string table's lengths add up to its text");
        Self { text, ends }
    }

    pub const fn len(&self) -> usize {
        N
    }

    pub const fn is_empty(&self) -> bool {
        N == 0
    }

    /// String `i`; out of range panics, as a slice's index does.
    pub fn get(&self, i: usize) -> &'static str {
        piece(self.text, &self.ends, i)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &'static str> + '_ {
        (0..N).map(|i| self.get(i))
    }
}

/// `N / 2` rows of two strings (a key and its value), packed as one [`StrTable`].
pub struct StrPairs<const N: usize>(StrTable<N>);

impl<const N: usize> StrPairs<N> {
    /// What [`str_pairs!`](crate::str_pairs) calls: the lengths of key, value, key, value...
    pub const fn new(text: &'static str, lens: [usize; N]) -> Self {
        assert!(N % 2 == 0, "pairs");
        Self(StrTable::new(text, lens))
    }

    /// The number of rows.
    pub const fn len(&self) -> usize {
        N / 2
    }

    pub const fn is_empty(&self) -> bool {
        N == 0
    }

    /// Row `i`: (key, value).
    pub fn pair(&self, i: usize) -> (&'static str, &'static str) {
        (self.0.get(2 * i), self.0.get(2 * i + 1))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&'static str, &'static str)> + '_ {
        (0..N / 2).map(|i| self.pair(i))
    }
}

/// The one copy of the lookup, whatever the table's size (a generic one would be made again
/// for every `N`).
#[inline(never)]
fn piece(text: &'static str, ends: &[u32], i: usize) -> &'static str {
    let start = if i == 0 { 0 } else { ends[i - 1] as usize };
    &text[start..ends[i] as usize]
}

/// `str_table!(pub static NAMES = ["a", "b", ...]);`: a [`StrTable`] of string literals.
#[macro_export]
macro_rules! str_table {
    ($(#[$m:meta])* $vis:vis static $name:ident = [$($s:literal),* $(,)?] $(;)?) => {
        $(#[$m])*
        $vis static $name: $crate::strtab::StrTable<{ <[&str]>::len(&[$($s),*]) }> =
            $crate::strtab::StrTable::new(concat!($($s),*), [$($s.len()),*]);
    };
}

/// `str_pairs!(pub static ROWS = [("key", "value"), ...]);`: a [`StrPairs`] of literals.
#[macro_export]
macro_rules! str_pairs {
    ($(#[$m:meta])* $vis:vis static $name:ident = [$(($k:literal, $v:literal)),* $(,)?] $(;)?) => {
        $(#[$m])*
        $vis static $name: $crate::strtab::StrPairs<{ <[&str]>::len(&[$($k, $v),*]) }> =
            $crate::strtab::StrPairs::new(concat!($($k, $v),*), [$($k.len(), $v.len()),*]);
    };
}

#[cfg(test)]
mod tests {
    crate::str_table!(static EMPTY = []);
    crate::str_table!(static WORDS = ["", "olá", "a\"b\n", "", "end"]);
    crate::str_pairs!(static ROWS = [("Close", "Fechar"), ("", "x"), ("%1 items", "%1 itens")]);

    #[test]
    fn a_table_gives_back_each_string() {
        assert_eq!(EMPTY.len(), 0);
        assert!(EMPTY.is_empty());
        assert_eq!(WORDS.len(), 5);
        let all: Vec<&str> = WORDS.iter().collect();
        assert_eq!(all, ["", "olá", "a\"b\n", "", "end"]);
    }

    #[test]
    fn pairs_give_back_each_row() {
        assert_eq!(ROWS.len(), 3);
        assert_eq!(ROWS.pair(0), ("Close", "Fechar"));
        assert_eq!(ROWS.pair(1), ("", "x"));
        assert_eq!(ROWS.iter().last(), Some(("%1 items", "%1 itens")));
    }

    #[test]
    #[should_panic]
    fn out_of_range_panics() {
        let _ = WORDS.get(5);
    }
}
