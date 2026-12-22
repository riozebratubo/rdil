//! The Win32 clipboard, as bytes (what DIL's dil_clipboard_win32.cpp and
//! dil_desktop.cpp's clipboard_text do with it): opened with a few tries, formats read
//! and put as whole blocks. What the bytes mean (DIBs, CF_HTML, DROPFILES) is the host's.

use core::ffi::c_void;
use core::ptr::null_mut;

type Handle = *mut c_void;

pub const CF_TEXT: u32 = 1;
pub const CF_DIB: u32 = 8;
pub const CF_UNICODETEXT: u32 = 13;
pub const CF_HDROP: u32 = 15;
pub const CF_DIBV5: u32 = 17;
const GMEM_MOVEABLE: u32 = 0x0002;
const GMEM_ZEROINIT: u32 = 0x0040;

#[link(name = "user32")]
unsafe extern "system" {
    fn OpenClipboard(owner: Handle) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(format: u32) -> Handle;
    fn SetClipboardData(format: u32, h: Handle) -> Handle;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn EnumClipboardFormats(format: u32) -> u32;
    fn GetClipboardFormatNameW(format: u32, name: *mut u16, n: i32) -> i32;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn GetClipboardSequenceNumber() -> u32;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Handle, menu: Handle, instance: Handle, param: *mut c_void) -> Handle;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, n: usize) -> Handle;
    fn GlobalFree(h: Handle) -> Handle;
    fn GlobalLock(h: Handle) -> *mut c_void;
    fn GlobalUnlock(h: Handle) -> i32;
    fn GlobalSize(h: Handle) -> usize;
    fn Sleep(ms: u32);
}

pub fn register_format(name: &str) -> u32 {
    let w = crate::win::wide(name);
    // SAFETY: a NUL-terminated name.
    unsafe { RegisterClipboardFormatW(w.as_ptr()) }
}

pub fn available(format: u32) -> bool {
    // SAFETY: a plain query; needs no open clipboard.
    unsafe { IsClipboardFormatAvailable(format) != 0 }
}

/// Moves with every change of the clipboard's contents.
pub fn sequence() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetClipboardSequenceNumber() }
}

/// A format's registered name ("" for a standard or nameless one).
pub fn format_name(format: u32) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: a buffer of the size said.
    let n = unsafe { GetClipboardFormatNameW(format, buf.as_mut_ptr(), 256) };
    if n <= 0 { String::new() } else { String::from_utf16_lossy(&buf[..n as usize]) }
}

thread_local! {
    /// A message-only window of rdil's own, the clipboard's owner when it writes: opened
    /// with none, EmptyClipboard leaves it ownerless and SetClipboardData then fails.
    static OWNER: Handle = {
        let class = crate::win::wide("STATIC");
        let empty = [0u16];
        // SAFETY: a message-only STATIC window (HWND_MESSAGE is -3), kept for the thread.
        unsafe { CreateWindowExW(0, class.as_ptr(), empty.as_ptr(), 0, 0, 0, 0, 0, -3isize as Handle, null_mut(), null_mut(), null_mut()) }
    };
}

/// The clipboard, open for as long as this lives.
pub struct Open(());

impl Open {
    /// Opened with a few tries (another program may have it this instant). `owned`: with
    /// rdil's own window as the owner, which a write needs.
    pub fn new(owned: bool) -> Option<Open> {
        let owner = if owned { OWNER.with(|o| *o) } else { null_mut() };
        for _ in 0..10 {
            // SAFETY: a window of ours or none.
            if unsafe { OpenClipboard(owner) } != 0 {
                return Some(Open(()));
            }
            // SAFETY: a plain call.
            unsafe { Sleep(10) };
        }
        None
    }

    pub fn empty(&self) -> bool {
        // SAFETY: the clipboard is open (this value exists).
        unsafe { EmptyClipboard() != 0 }
    }

    /// The format's block, whole.
    pub fn get(&self, format: u32) -> Option<Vec<u8>> {
        // SAFETY: the clipboard is open; the block is read within its GlobalSize while
        // locked, then unlocked.
        unsafe {
            let h = GetClipboardData(format);
            if h.is_null() {
                return None;
            }
            let n = GlobalSize(h);
            let p = GlobalLock(h) as *const u8;
            if p.is_null() {
                return None;
            }
            let v = core::slice::from_raw_parts(p, n).to_vec();
            GlobalUnlock(h);
            Some(v)
        }
    }

    /// Puts `bytes` as the format's block. False when the system did not take it.
    pub fn set(&self, format: u32, bytes: &[u8]) -> bool {
        // SAFETY: a moveable block of at least one byte (a 0-byte one is allocated
        // discarded), filled while locked; the system owns it once SetClipboardData took
        // it, and it is freed here otherwise.
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len().max(1));
            if h.is_null() {
                return false;
            }
            let p = GlobalLock(h) as *mut u8;
            if p.is_null() {
                GlobalFree(h);
                return false;
            }
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            GlobalUnlock(h);
            if SetClipboardData(format, h).is_null() {
                GlobalFree(h);
                return false;
            }
            true
        }
    }

    /// Every format on the clipboard, in its order.
    pub fn formats(&self) -> Vec<u32> {
        let mut out = Vec::new();
        // SAFETY: the clipboard is open.
        let mut f = unsafe { EnumClipboardFormats(0) };
        while f != 0 {
            out.push(f);
            // SAFETY: as above.
            f = unsafe { EnumClipboardFormats(f) };
        }
        out
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: opened by new().
        unsafe { CloseClipboard() };
    }
}
