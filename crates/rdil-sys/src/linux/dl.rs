//! A typed `dlopen` loader (DIL's dil_dl.h).
//!
//! The Linux binary links only the C library. Wayland, X11, xkbcommon, EGL, libdecor and
//! fontconfig are opened at run time, so a machine without one still starts the app: the
//! matching feature is absent, said once in the log, and nothing else changes.
//!
//! A library is a list of its functions, written once:
//!
//! ```ignore
//! library! {
//!     pub struct Xkb = ["libxkbcommon.so.0"] {
//!         fn xkb_context_new(i32) -> *mut c_void;
//!     } optional {
//!         fn xkb_keymap_key_get_mods_for_level(*mut c_void, u32) -> usize;
//!     }
//! }
//! if let Some(x) = Xkb::get() { ... }
//! ```
//!
//! `get()` loads on first use and answers None when the library, or a function that is
//! not optional, is missing.

use core::ffi::{CStr, c_char, c_int, c_void};

const RTLD_NOW: c_int = 2;

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

/// A shared library, held open until the value goes.
#[derive(Debug)]
pub struct Library(*mut c_void);

// SAFETY: a handle from dlopen, which every thread may use.
unsafe impl Send for Library {}
// SAFETY: as above.
unsafe impl Sync for Library {}

impl Library {
    /// The first of `names` (sonames, or paths) that loads.
    pub fn open(names: &[&CStr]) -> Option<Library> {
        names.iter().find_map(|n| {
            // SAFETY: a NUL-terminated name. Loading runs the library's initialisers:
            // what is named here is the system's own, or what the caller built.
            let h = unsafe { dlopen(n.as_ptr(), RTLD_NOW) };
            // `then`, not `then_some`: a Library made for a null handle would be dropped
            // at once, and glibc 2.31's dlclose(NULL) crashes (newer ones do not).
            (!h.is_null()).then(|| Library(h))
        })
    }

    /// The address of a symbol; None when the library has none of that name. What it is a
    /// function of is the caller's to know.
    pub fn symbol(&self, name: &CStr) -> Option<*mut c_void> {
        // SAFETY: a live handle and a NUL-terminated name.
        let p = unsafe { dlsym(self.0, name.as_ptr()) };
        (!p.is_null()).then_some(p)
    }

    /// Kept loaded for the rest of the process.
    pub fn leak(self) {
        core::mem::forget(self);
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the handle this value opened; the function pointers taken from it go
        // with the value that holds them.
        unsafe { dlclose(self.0) };
    }
}

/// Said once per library a machine does not have: the host degrades.
pub fn log_absent(what: &str, detail: &str) {
    eprintln!("rdil: {what} absent ({detail}): the feature it gives is off");
}

macro_rules! library {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident = [$($so:literal),+ $(,)?] {
            $(fn $f:ident($($a:ty),* $(,)?) $(-> $r:ty)?;)*
        }
        $(optional {
            $(fn $of:ident($($oa:ty),* $(,)?) $(-> $or:ty)?;)*
        })?
    ) => {
        $(#[$meta])*
        #[allow(non_snake_case, dead_code)]
        #[derive(Debug)]
        $vis struct $name {
            $($vis $f: unsafe extern "C" fn($($a),*) $(-> $r)?,)*
            $($($vis $of: Option<unsafe extern "C" fn($($oa),*) $(-> $or)?>,)*)?
        }

        impl $name {
            pub fn get() -> Option<&'static $name> {
                static CELL: std::sync::OnceLock<Option<$name>> = std::sync::OnceLock::new();
                CELL.get_or_init($name::load).as_ref()
            }

            fn load() -> Option<$name> {
                let names: &[&core::ffi::CStr] = &[$($crate::linux::dl::cstr(concat!($so, "\0"))),+];
                let Some(lib) = $crate::linux::dl::Library::open(names) else {
                    $crate::linux::dl::log_absent(stringify!($name), "no such library");
                    return None;
                };
                let all = $name {
                    $($f: {
                        let Some(p) = lib.symbol($crate::linux::dl::cstr(concat!(stringify!($f), "\0"))) else {
                            $crate::linux::dl::log_absent(stringify!($name), concat!("no ", stringify!($f)));
                            return None;
                        };
                        // SAFETY: the symbol of this name, whose signature is the one
                        // declared (the library's own header).
                        unsafe { core::mem::transmute::<*mut core::ffi::c_void, unsafe extern "C" fn($($a),*) $(-> $r)?>(p) }
                    },)*
                    $($($of: lib.symbol($crate::linux::dl::cstr(concat!(stringify!($of), "\0"))).map(|p| {
                        // SAFETY: as above.
                        unsafe { core::mem::transmute::<*mut core::ffi::c_void, unsafe extern "C" fn($($oa),*) $(-> $or)?>(p) }
                    }),)*)?
                };
                lib.leak();
                Some(all)
            }
        }
    };
}
pub(crate) use library;

/// A literal with its NUL, as a C string.
pub fn cstr(s: &'static str) -> &'static CStr {
    CStr::from_bytes_with_nul(s.as_bytes()).expect("a literal ending in NUL")
}
