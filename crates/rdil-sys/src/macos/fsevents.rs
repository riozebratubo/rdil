//! Everything that changes under a folder, however deep, as the system tells it: an FSEvents
//! stream with file-level events, served on a queue of the caller's.

use super::cf::{self, CFArrayRef, CFIndex, CFStringRef};
use super::queue::Queue;
use core::ffi::{CStr, c_char, c_void};
use core::ptr::null;
use std::ffi::{CString, OsStr};
use std::os::unix::ffi::OsStrExt;

/// Changes were lost: what is under the path is to be read again.
pub const LOST: u32 = 0x1 | 0x2 | 0x4;
/// Not of an item: the stream's own.
pub const OWN: u32 = 0x8 | 0x10;
/// The folder followed, or one above it, was renamed or removed.
pub const ROOT_CHANGED: u32 = 0x20;
pub const UNMOUNT: u32 = 0x80;
pub const CREATED: u32 = 0x100;
pub const REMOVED: u32 = 0x200;
pub const RENAMED: u32 = 0x800;
pub const IS_DIR: u32 = 0x2_0000;

#[repr(C)]
struct Context {
    version: CFIndex,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
}

type Callback = extern "C" fn(*const c_void, *mut c_void, usize, *mut c_void, *const u32, *const u64);

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn FSEventStreamCreate(alloc: *const c_void, cb: Callback, ctx: *const Context, paths: CFArrayRef, since: u64, latency: f64, flags: u32) -> *mut c_void;
    fn FSEventStreamSetDispatchQueue(s: *mut c_void, q: *mut c_void);
    fn FSEventStreamStart(s: *mut c_void) -> u8;
    fn FSEventStreamStop(s: *mut c_void);
    fn FSEventStreamInvalidate(s: *mut c_void);
    fn FSEventStreamRelease(s: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFStringCreateWithFileSystemRepresentation(alloc: *const c_void, path: *const c_char) -> CFStringRef;
    fn CFArrayCreate(alloc: *const c_void, values: *const *const c_void, n: CFIndex, callbacks: *const c_void) -> CFArrayRef;
}

/// Told each change: the item's path as the system spells it, and what is known of it (the
/// constants above, together).
pub type Said = Box<dyn FnMut(&mut dyn Iterator<Item = (&OsStr, u32)>) + Send>;

/// A folder followed until this is dropped. Never dropped on its own queue.
pub struct Stream {
    stream: *mut c_void,
    /// the callback's: freed once the stream is let go of
    said: *mut Said,
    queue: Queue,
}

// SAFETY: the stream is only touched from `new` and `drop`, and served on its queue; `said` is
// Send and only called there.
unsafe impl Send for Stream {}

impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stream")
    }
}

extern "C" fn told(_stream: *const c_void, info: *mut c_void, n: usize, paths: *mut c_void, flags: *const u32, _ids: *const u64) {
    let paths = paths as *const *const c_char;
    // SAFETY: `info` is the stream's own Said, called from its serial queue alone; the system
    // gives `n` NUL-terminated paths and `n` flags, for the length of the call.
    unsafe {
        let said = &mut *(info as *mut Said);
        said(&mut (0..n).map(|i| (OsStr::from_bytes(CStr::from_ptr(*paths.add(i)).to_bytes()), *flags.add(i))));
    }
}

impl Stream {
    /// `said` is called on `queue`, changes of `latency` seconds together. None: the folder
    /// cannot be followed.
    pub fn new(folder: &OsStr, latency: f64, queue: Queue, said: Said) -> Option<Stream> {
        const SINCE_NOW: u64 = u64::MAX;
        // kFSEventStreamCreateFlagNoDefer | WatchRoot | FileEvents
        const FLAGS: u32 = 0x2 | 0x4 | 0x10;
        let path = CString::new(folder.as_bytes()).ok()?;
        // SAFETY: a NUL-terminated path; the array keeps the string, the stream the array.
        unsafe {
            let s = CFStringCreateWithFileSystemRepresentation(null(), path.as_ptr());
            if s.is_null() {
                return None;
            }
            let list = CFArrayCreate(null(), &s, 1, &raw const kCFTypeArrayCallBacks);
            cf::CFRelease(s);
            if list.is_null() {
                return None;
            }
            let said = Box::into_raw(Box::new(said));
            let ctx = Context { version: 0, info: said.cast(), retain: null(), release: null(), copy_description: null() };
            let stream = FSEventStreamCreate(null(), told, &ctx, list, SINCE_NOW, latency, FLAGS);
            cf::CFRelease(list);
            if stream.is_null() {
                drop(Box::from_raw(said));
                return None;
            }
            FSEventStreamSetDispatchQueue(stream, queue.raw());
            if FSEventStreamStart(stream) == 0 {
                FSEventStreamInvalidate(stream);
                FSEventStreamRelease(stream);
                drop(Box::from_raw(said));
                return None;
            }
            Some(Stream { stream, said, queue })
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let (stream, said) = (self.stream, self.said);
        // Ended on its queue, behind whatever the queue is at: nothing is told once this
        // returns.
        // SAFETY: the stream made by `new`, let go of once; `said` is no longer called then.
        self.queue.sync(|| unsafe {
            FSEventStreamStop(stream);
            FSEventStreamInvalidate(stream);
            FSEventStreamRelease(stream);
            drop(Box::from_raw(said));
        });
    }
}
