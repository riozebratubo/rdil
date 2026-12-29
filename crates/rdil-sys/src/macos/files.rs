//! The Finder's Trash (D92 stage 4; DIL's dil_files_trash_apple.mm): NSFileManager's
//! trashItemAtURL:resultingItemURL:error:, which names where the item went (the volume's
//! own .Trashes for one on another disk), so it can be moved back.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::objc::{self, Id, msg, ns_string, string_of};
use core::ffi::{CStr, c_char, c_void};
use core::ptr::null_mut;
use std::ffi::{CString, OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

fn trash_url(url: Id) -> Result<Id, Id> {
    let fm: Id = msg!(Id; objc::class(c"NSFileManager"), "defaultManager");
    let mut went: Id = null_mut();
    let mut err: Id = null_mut();
    let ok: objc::Bool = msg!(objc::Bool; fm, "trashItemAtURL:resultingItemURL:error:", url => Id, &mut went as *mut Id => *mut Id, &mut err as *mut Id => *mut Id);
    if objc::is(ok) { Ok(went) } else { Err(err) }
}

/// `path` into the Trash: where it is now, or why it could not go.
pub fn trash(path: &str) -> Result<String, String> {
    let _pool = objc::Pool::new();
    match trash_url(msg!(Id; objc::class(c"NSURL"), "fileURLWithPath:", ns_string(path) => Id)) {
        Ok(went) => Ok(string_of(if went.is_null() { null_mut::<c_void>().cast() } else { msg!(Id; went, "path") })),
        Err(err) => {
            let why = if err.is_null() { String::new() } else { string_of(msg!(Id; err, "localizedDescription")) };
            Err(if why.is_empty() { "the file could not be put in the Trash".into() } else { why })
        }
    }
}

/// The same by the path's own bytes, the error as an errno (ENOTSUP: its volume has no
/// Trash). `dir`: it is a folder (nothing is asked of the item, and a link stays a link).
pub fn trash_item(path: &OsStr, dir: bool) -> Result<OsString, i32> {
    const EINVAL: i32 = 22;
    let _pool = objc::Pool::new();
    let p = CString::new(path.as_bytes()).map_err(|_| EINVAL)?;
    let url: Id = msg!(Id; objc::class(c"NSURL"), "fileURLWithFileSystemRepresentation:isDirectory:relativeToURL:",
        p.as_ptr() => *const c_char, objc::yes(dir) => objc::Bool, null_mut() => Id);
    if url.is_null() {
        return Err(EINVAL);
    }
    let went = trash_url(url).map_err(errno_of)?;
    if went.is_null() {
        return Err(EIO);
    }
    let at: *const c_char = msg!(*const c_char; went, "fileSystemRepresentation");
    if at.is_null() {
        return Err(EIO);
    }
    // SAFETY: a NUL-terminated string that lives as long as the pool.
    Ok(OsString::from_vec(unsafe { CStr::from_ptr(at) }.to_bytes().to_vec()))
}

const EIO: i32 = 5;

/// An NSError of a file's as an errno: its own, or that of the error under it.
fn errno_of(error: Id) -> i32 {
    if error.is_null() {
        return EIO;
    }
    let domain = |e: Id| string_of(msg!(Id; e, "domain"));
    let code = |e: Id| msg!(isize; e, "code");
    let cocoa = domain(error) == "NSCocoaErrorDomain";
    if cocoa && code(error) == 3328 {
        return 45; // NSFeatureUnsupportedError: the volume has no trash (ENOTSUP)
    }
    let mut e = error;
    while !e.is_null() {
        if domain(e) == "NSPOSIXErrorDomain" && code(e) > 0 {
            return code(e) as i32;
        }
        let info: Id = msg!(Id; e, "userInfo");
        e = if info.is_null() { null_mut() } else { msg!(Id; info, "objectForKey:", ns_string("NSUnderlyingError") => Id) };
    }
    match code(error) {
        4 | 260 if cocoa => 2,    // no such file: ENOENT
        257 | 513 if cocoa => 13, // no permission to read, to write: EACCES
        642 if cocoa => 30,       // the volume is read-only: EROFS
        640 if cocoa => 28,       // out of space: ENOSPC
        _ => EIO,
    }
}
