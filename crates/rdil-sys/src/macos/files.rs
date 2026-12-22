//! The Finder's Trash (D92 stage 4; DIL's dil_files_trash_apple.mm): NSFileManager's
//! trashItemAtURL:resultingItemURL:error:, which names where the item went (the volume's
//! own .Trashes for one on another disk), so it can be moved back.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::objc::{self, Id, msg, ns_string, string_of};
use core::ffi::c_void;

/// `path` into the Trash: where it is now, or why it could not go.
pub fn trash(path: &str) -> Result<String, String> {
    let _pool = objc::Pool::new();
    let url: Id = msg!(Id; objc::class(c"NSURL"), "fileURLWithPath:", ns_string(path) => Id);
    let fm: Id = msg!(Id; objc::class(c"NSFileManager"), "defaultManager");
    let mut went: Id = core::ptr::null_mut();
    let mut err: Id = core::ptr::null_mut();
    let ok: objc::Bool = msg!(objc::Bool; fm, "trashItemAtURL:resultingItemURL:error:", url => Id, &mut went as *mut Id => *mut Id, &mut err as *mut Id => *mut Id);
    if !objc::is(ok) {
        let why = if err.is_null() { String::new() } else { string_of(msg!(Id; err, "localizedDescription")) };
        return Err(if why.is_empty() { "the file could not be put in the Trash".into() } else { why });
    }
    let p: Id = if went.is_null() { core::ptr::null_mut::<c_void>().cast() } else { msg!(Id; went, "path") };
    Ok(string_of(p))
}
