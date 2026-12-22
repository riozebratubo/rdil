//! Plain data seen as its bytes: what a renderer hands a GPU without copying it first
//! (a frame's vertices and indices, as DIL uploads its vectors' own memory).
//!
//! `unsafe` by choice, with a safe surface (DECISIONS.md D3; UNSAFE_LEDGER.md #2): a type
//! promises once, with `unsafe impl Pod`, that it is plain; everything after is safe.

/// A type whose values are just their bytes.
///
/// # Safety
/// The type is `#[repr(C)]` (or a primitive number), has no padding anywhere, and holds
/// nothing but plain numbers -- no reference, pointer, `bool`, `char` or enum.
pub unsafe trait Pod: Copy + 'static {}

// SAFETY: primitive numbers have no padding and every bit pattern is one of their values.
unsafe impl Pod for u8 {}
// SAFETY: as above.
unsafe impl Pod for u16 {}
// SAFETY: as above.
unsafe impl Pod for u32 {}
// SAFETY: as above.
unsafe impl Pod for i32 {}
// SAFETY: as above.
unsafe impl Pod for f32 {}

/// The bytes of a slice of plain values, in memory order.
pub fn bytes_of<T: Pod>(s: &[T]) -> &[u8] {
    // SAFETY: `T: Pod` has no padding, so every one of the slice's `size_of_val` bytes is
    // initialised; a `u8` has no alignment to satisfy; the borrow is the slice's own.
    unsafe { core::slice::from_raw_parts(s.as_ptr() as *const u8, core::mem::size_of_val(s)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_bytes() {
        assert_eq!(bytes_of(&[0x0403_0201u32, 0x0807_0605]), &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(bytes_of(&[1.0f32]), &1.0f32.to_ne_bytes());
        assert!(bytes_of::<u16>(&[]).is_empty());
    }
}
