# R9: the Win32 pieces single instance and file associations need, into rdil-sys/win.rs.
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'
p = f'{root}/crates/rdil-sys/src/win.rs'
s = open(p, encoding='utf-8').read()


def sub(old, new):
    global s
    assert s.count(old) == 1, old[:80]
    s = s.replace(old, new, 1)


sub('''const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;''', '''const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
const HKEY_CLASSES_ROOT: isize = 0x8000_0000_u32 as i32 as isize;''')

s += '''
// ---- single instance, file associations ----

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(attrs: *const c_void, owner: BOOL, name: *const u16) -> Handle;
    fn GetLastError() -> u32;
    fn GetFullPathNameW(name: *const u16, n: u32, buf: *mut u16, file: *mut *mut u16) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHChangeNotify(event: i32, flags: u32, a: *const c_void, b: *const c_void);
}

/// A named mutex, held for the life of the process: true when this call made it (the
/// first instance), false when one was there already.
pub fn hold_named_mutex(name: &str) -> bool {
    let n = wide(name);
    // SAFETY: a NUL-terminated name; the handle is left open on purpose, for the process.
    unsafe {
        CreateMutexW(null(), 0, n.as_ptr());
        GetLastError() != 183 // ERROR_ALREADY_EXISTS
    }
}

/// A path made absolute against the current folder; the path as it was when that fails.
pub fn full_path(p: &str) -> String {
    let w = wide(p);
    let mut buf = vec![0u16; 32768];
    // SAFETY: a buffer of the size said; the answer is the length written, or more than
    // the buffer when it did not fit.
    let got = unsafe { GetFullPathNameW(w.as_ptr(), buf.len() as u32, buf.as_mut_ptr(), null_mut()) } as usize;
    if got == 0 || got >= buf.len() {
        return p.to_string();
    }
    String::from_utf16_lossy(&buf[..got])
}

/// The default value of a key under HKEY_CLASSES_ROOT (the merged view of the user's and
/// the machine's classes); None when it has none or it is empty.
pub fn reg_classes_default(sub: &str) -> Option<String> {
    let s = wide(sub);
    let mut buf = vec![0u16; 260];
    let (mut kind, mut size) = (0u32, (buf.len() * 2) as u32);
    // SAFETY: as reg_string.
    if unsafe { RegGetValueW(HKEY_CLASSES_ROOT, s.as_ptr(), null(), RRF_RT_REG_SZ, &mut kind, buf.as_mut_ptr() as *mut c_void, &mut size) } != ERROR_SUCCESS {
        return None;
    }
    Some(narrow(&buf)).filter(|v| !v.is_empty())
}

/// A value of no type and no data under HKEY_CURRENT_USER (an OpenWithProgids entry),
/// making the key.
pub fn reg_set_none(sub: &str, name: &str) -> bool {
    let (s, n) = (wide(sub), wide(name));
    let mut k: isize = 0;
    // SAFETY: as reg_set_string, with REG_NONE (0) and no data.
    unsafe {
        if RegCreateKeyExW(HKEY_CURRENT_USER, s.as_ptr(), 0, null(), 0, KEY_WRITE, null(), &mut k, null_mut()) != ERROR_SUCCESS {
            return false;
        }
        let r = RegSetValueExW(k, n.as_ptr(), 0, 0, null(), 0);
        RegCloseKey(k);
        r == ERROR_SUCCESS
    }
}

/// Tells the shell the file associations changed (SHCNE_ASSOCCHANGED).
pub fn associations_changed() {
    // SAFETY: SHCNE_ASSOCCHANGED with SHCNF_IDLIST and no items.
    unsafe { SHChangeNotify(0x0800_0000, 0, null(), null()) };
}
'''
open(p, 'w', encoding='utf-8').write(s)
