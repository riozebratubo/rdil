//! COM for the Windows host's clients (the shell's dialogs, the taskbar, ...): a GUID, a
//! counted reference, a vtable slot, the apartment. The same pattern as d3d11.rs's, shared
//! by the modules written for R9.

use core::ffi::c_void;
use core::ptr::null_mut;

pub(crate) type Obj = *mut c_void;
pub type Hresult = i32;

pub const E_FAIL: Hresult = 0x8000_4005_u32 as i32;
/// HRESULT_FROM_WIN32(ERROR_CANCELLED): the person cancelled a dialog.
pub const E_CANCELLED: Hresult = 0x8007_04C7_u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

pub const SLOT_QUERY: usize = 0;
pub(crate) const SLOT_ADDREF: usize = 1;
pub(crate) const SLOT_RELEASE: usize = 2;

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
const CLSCTX_INPROC_SERVER: u32 = 0x1;
const CLSCTX_ALL: u32 = 0x17;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> Hresult;
    fn CoUninitialize();
    fn CoCreateInstance(clsid: *const Guid, outer: Obj, ctx: u32, iid: *const Guid, out: *mut Obj) -> Hresult;
    pub(crate) fn CoTaskMemFree(p: *mut c_void);
    fn OleInitialize(reserved: *mut c_void) -> Hresult;
}

/// The method in slot `i` of a COM object's vtable, as the function type `F`.
///
/// # Safety
/// `obj` is a live COM object whose slot `i` has the signature `F`.
pub(crate) unsafe fn slot<F: Copy>(obj: Obj, i: usize) -> F {
    // SAFETY: a COM object starts with a pointer to its vtable, an array of function
    // pointers; the caller vouches for the slot and its type.
    unsafe {
        let vt = *(obj as *const *const *const c_void);
        core::mem::transmute_copy::<*const c_void, F>(&*vt.add(i))
    }
}

/// A COM reference: one count held, given back when it goes.
pub(crate) struct Com(pub(crate) Obj);

impl Com {
    /// What a creating call wrote: the reference, or the failure.
    pub(crate) fn made(hr: Hresult, p: Obj) -> Result<Com, Hresult> {
        if hr < 0 {
            Err(hr)
        } else if p.is_null() {
            Err(E_FAIL)
        } else {
            Ok(Com(p))
        }
    }

    /// A reference to an object someone else holds (a callback's argument): one more count
    /// taken.
    ///
    /// # Safety
    /// `p` is a live COM object (or null: None).
    pub(crate) unsafe fn borrowed(p: Obj) -> Option<Com> {
        if p.is_null() {
            return None;
        }
        // SAFETY: the caller vouches for a live object; AddRef is IUnknown's slot 1.
        unsafe { slot::<unsafe extern "system" fn(Obj) -> u32>(p, SLOT_ADDREF)(p) };
        Some(Com(p))
    }

    pub(crate) fn create(clsid: &Guid, iid: &Guid, inproc: bool) -> Result<Com, Hresult> {
        let mut out = null_mut();
        // SAFETY: CoCreateInstance writes one reference of `iid` or nothing.
        let hr = unsafe { CoCreateInstance(clsid, null_mut(), if inproc { CLSCTX_INPROC_SERVER } else { CLSCTX_ALL }, iid, &mut out) };
        Com::made(hr, out)
    }
}

impl Clone for Com {
    fn clone(&self) -> Com {
        // SAFETY: IUnknown::AddRef on a live object; the new count is this clone's.
        unsafe { slot::<unsafe extern "system" fn(Obj) -> u32>(self.0, SLOT_ADDREF)(self.0) };
        Com(self.0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: IUnknown::Release, on the reference this holds.
        unsafe { slot::<unsafe extern "system" fn(Obj) -> u32>(self.0, SLOT_RELEASE)(self.0) };
    }
}

/// The thread's apartment (single-threaded), for as long as this lives; uninitialised on
/// drop when this call was what initialised it (S_FALSE counts: one CoUninitialize per
/// success).
pub struct Apartment(bool);

impl Apartment {
    pub fn new() -> Apartment {
        // SAFETY: a plain call.
        let hr = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        Apartment(hr >= 0)
    }
}

impl Apartment {
    /// The process's multithreaded apartment joined by this thread (a worker that calls
    /// free-threaded objects: WPD's devices).
    pub fn multithreaded() -> Apartment {
        // SAFETY: a plain call (COINIT_MULTITHREADED is 0).
        let hr = unsafe { CoInitializeEx(null_mut(), 0) };
        Apartment(hr >= 0)
    }
}

impl Default for Apartment {
    fn default() -> Self {
        Apartment::new()
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    }
}

/// OleInitialize for the thread (drag and drop, the clipboard's OLE side): what a window
/// that takes drops needs, before anything picks the other apartment.
pub fn ole_initialize() -> bool {
    // SAFETY: a plain call; kept for the life of the thread.
    unsafe { OleInitialize(null_mut()) >= 0 }
}

/// A wide string the system allocated (CoTaskMem), as UTF-8, freed.
///
/// # Safety
/// `p` is null or a NUL-terminated string from CoTaskMemAlloc that nothing else frees.
pub(crate) unsafe fn take_co_string(p: *mut u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: the caller vouches for a NUL-terminated string; read up to its NUL, then
    // freed once.
    unsafe {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        let s = String::from_utf16_lossy(core::slice::from_raw_parts(p, n));
        CoTaskMemFree(p as *mut c_void);
        s
    }
}
