//! A DLL loaded by path (the preview's reload DLL, D68): LoadLibraryW, GetProcAddress,
//! FreeLibrary when the value goes.

use core::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn FreeLibrary(m: *mut c_void) -> i32;
    fn GetLastError() -> u32;
}

pub struct Library {
    module: *mut c_void,
}

impl Library {
    /// Err: the system's error number.
    pub fn load(path: &str) -> Result<Library, u32> {
        let w: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated path. Loading runs the DLL's initialisers: the caller
        // loads only what it built.
        let module = unsafe { LoadLibraryW(w.as_ptr()) };
        if module.is_null() {
            // SAFETY: a plain query.
            return Err(unsafe { GetLastError() });
        }
        Ok(Library { module })
    }

    /// The address of an export; None when the DLL has none of that name. What it is a
    /// function of is the caller's to know.
    pub fn symbol(&self, name: &str) -> Option<*mut c_void> {
        let mut n = name.as_bytes().to_vec();
        n.push(0);
        // SAFETY: a live module and a NUL-terminated name.
        let p = unsafe { crate::win32::GetProcAddress(self.module as _, n.as_ptr() as *const core::ffi::c_char) };
        (!p.is_null()).then_some(p)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the module this value loaded; nothing of it is called afterwards (the
        // function pointers taken from it go with the value that holds them).
        unsafe { FreeLibrary(self.module) };
    }
}
