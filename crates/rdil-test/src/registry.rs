//! Test registration through a linker section (DECISIONS.md D13).
//!
//! Each `rdil_test!` (and its relatives) places one pointer to a static `TestDesc` in a
//! section of its own; the runner reads the section from its first entry to its last. It
//! works in any binary, a desktop test program or a device test app, with nothing to list
//! by hand, as DIL_TEST's static constructors do.
//!
//! - COFF (Windows): grouped sections `rdtst$a` (start marker), `rdtst$m` (entries),
//!   `rdtst$z` (end marker); the linker merges `rdtst$*` sorted by the part after `$`.
//!   It may pad between contributions with zeros, so an entry may be null: skipped.
//! - ELF (Linux, Android): section `rdil_tests`; the linker defines `__start_rdil_tests`
//!   and `__stop_rdil_tests`, and referencing them keeps the section through
//!   `--gc-sections`.
//! - Mach-O (macOS, iOS): section `__DATA,__rdil_tests`, bounded by the linker's
//!   `section$start$__DATA$__rdil_tests` / `section$end$...`.
//!
//! This is the unsafe core D13 names; it is in UNSAFE_LEDGER.md (entry 1).

/// What a test is, as the runner needs it.
pub struct TestDesc {
    pub suite: &'static str,
    pub name: &'static str,
    pub file: &'static str,
    pub line: u32,
    pub kind: TestKind,
}

/// The shapes a registration takes.
pub enum TestKind {
    /// `rdil_test!`
    Plain(fn()),
    /// `rdil_bench!`
    Bench(fn()),
    /// `rdil_test_rows!`: the row tags, and the body for row `i`.
    Rows { tags: fn() -> Vec<String>, run: fn(usize) },
    /// `rdil_test_f!`: the body (fixture made, init, body, cleanup), and the fixture
    /// type's suite hooks.
    Fixture { run: fn(), init_suite: fn(), cleanup_suite: fn() },
    /// `rdil_suite_hooks!`: hooks for a suite of plain tests.
    Hooks { init_suite: Option<fn()>, cleanup_suite: Option<fn()>, init: Option<fn()>, cleanup: Option<fn()> },
    /// `rdil_fail_on_warning!`
    FailOnWarning,
}

/// One slot of the section: a pointer, null for the markers and for linker padding.
#[repr(transparent)]
pub struct Entry(pub *const TestDesc);

// SAFETY: an Entry only ever points at a `static TestDesc`, which is immutable and
// lives for the whole program; sharing the pointer between threads is sharing `&'static`.
unsafe impl Sync for Entry {}

#[cfg(windows)]
mod section {
    use super::Entry;

    #[used]
    #[unsafe(link_section = "rdtst$a")]
    static START: Entry = Entry(core::ptr::null());

    #[used]
    #[unsafe(link_section = "rdtst$z")]
    static END: Entry = Entry(core::ptr::null());

    pub fn bounds() -> (*const Entry, *const Entry) {
        (&START as *const Entry, &END as *const Entry)
    }
}

#[cfg(all(unix, not(target_vendor = "apple")))]
mod section {
    use super::Entry;

    unsafe extern "C" {
        // bytes, as far as Rust is told: only their addresses are used (an Entry is no C type)
        static __start_rdil_tests: u8;
        static __stop_rdil_tests: u8;
    }

    // An entry of our own, so the section exists (and its bounds are defined) in a
    // program that registers no test at all.
    #[used]
    #[unsafe(link_section = "rdil_tests")]
    static NONE: Entry = Entry(core::ptr::null());

    pub fn bounds() -> (*const Entry, *const Entry) {
        // only the addresses of the linker's bound symbols: nothing is read through them here
        ((&raw const __start_rdil_tests).cast(), (&raw const __stop_rdil_tests).cast())
    }
}

#[cfg(target_vendor = "apple")]
mod section {
    use super::Entry;

    unsafe extern "C" {
        #[link_name = "\x01section$start$__DATA$__rdil_tests"]
        static START: u8;
        #[link_name = "\x01section$end$__DATA$__rdil_tests"]
        static END: u8;
    }

    #[used]
    #[unsafe(link_section = "__DATA,__rdil_tests")]
    static NONE: Entry = Entry(core::ptr::null());

    pub fn bounds() -> (*const Entry, *const Entry) {
        // as on ELF: addresses only
        ((&raw const START).cast(), (&raw const END).cast())
    }
}

/// Every registration in the program, in section order (markers and padding left out).
pub fn all() -> Vec<&'static TestDesc> {
    let (start, end) = section::bounds();
    let mut out = Vec::new();
    let mut p = start;
    while p < end {
        // SAFETY: [start, end) is the section the linker built from `Entry` statics
        // (and, on COFF, zero padding, which reads as a null `Entry`): every
        // pointer-aligned slot in it is a valid `Entry`. A non-null entry points at a
        // `static TestDesc`.
        unsafe {
            let e = &*p;
            if !e.0.is_null() {
                out.push(&*e.0);
            }
            p = p.add(1);
        }
    }
    out
}
