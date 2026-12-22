//! Selectors as clang emits them (the Mac and iOS; the size work after R12): each named
//! selector is a string in `__TEXT,__objc_methname` and a pointer to it in
//! `__DATA,__objc_selrefs`, which dyld replaces with the unique selector when it loads the
//! image. Using one is then a single load, where a lookup cached at first use
//! (`sel_registerName`) was some 25 bytes of code at each of hundreds of places.
//!
//! dyld fixes selector references only in an image that has an `__objc_imageinfo` section:
//! [`IMAGE_INFO`] is it (version 0, flags 64: "the image has categories... and is
//! not GC" as clang writes it for a modern runtime).

/// A selector reference: what dyld rewrites, so read through a volatile load (the compiler
/// must not take the string's address for its value).
#[repr(transparent)]
pub struct SelRef(pub core::cell::UnsafeCell<*const u8>);

// SAFETY: written once, by dyld, before any code of the image runs; only read after.
unsafe impl Sync for SelRef {}

impl SelRef {
    #[inline(always)]
    pub fn get(&'static self) -> *mut core::ffi::c_void {
        // SAFETY: a pointer-sized static of ours, readable for the life of the process.
        unsafe { core::ptr::read_volatile(self.0.get()) }.cast_mut().cast()
    }
}

#[used]
#[unsafe(link_section = "__DATA,__objc_imageinfo,regular,no_dead_strip")]
pub static IMAGE_INFO: [u32; 2] = [0, 64];

/// A plain static beside [`IMAGE_INFO`], in the same object file: ld64 keeps no name in the
/// image-info section, so a build of many object files loads that one by naming this.
#[doc(hidden)]
pub static IMAGE_INFO_ANCHOR: u8 = 0;

/// A NUL-terminated name as an array, for a static (`concat!` gives a `&str`).
pub const fn name_array<const L: usize>(s: &[u8]) -> [u8; L] {
    let mut a = [0u8; L];
    let mut i = 0;
    while i < L && i < s.len() {
        a[i] = s[i];
        i += 1;
    }
    a
}

/// The selector `name`, as a dyld-fixed reference.
#[macro_export]
#[doc(hidden)]
macro_rules! apple_sel {
    ($name:literal) => {{
        const N: &[u8] = concat!($name, "\0").as_bytes();
        #[unsafe(link_section = "__TEXT,__objc_methname,cstring_literals")]
        static NAME: [u8; N.len()] = $crate::apple_sel::name_array::<{ N.len() }>(N);
        // (dyld fixes only a section of literal pointers, as clang writes it)
        #[unsafe(link_section = "__DATA,__objc_selrefs,literal_pointers,no_dead_strip")]
        static REF: $crate::apple_sel::SelRef = $crate::apple_sel::SelRef(core::cell::UnsafeCell::new(NAME.as_ptr()));
        // ld64 keeps no names in a literal section, so the reference must be read in the
        // object file that holds it. A release build is one (fat LTO, one codegen unit: D5)
        // and reads it in place; a debug build compiles a closure or an inlined function in
        // whichever crate calls it, so there it is read by a function of its own, beside it.
        // That one also names IMAGE_INFO: in a build of many object files nothing else
        // would load the one that holds it, and without it dyld fixes no reference.
        #[cfg_attr(debug_assertions, inline(never))]
        #[cfg_attr(not(debug_assertions), inline(always))]
        fn sel() -> *mut core::ffi::c_void {
            #[cfg(debug_assertions)]
            core::hint::black_box(&$crate::apple_sel::IMAGE_INFO_ANCHOR);
            REF.get()
        }
        sel()
    }};
}
