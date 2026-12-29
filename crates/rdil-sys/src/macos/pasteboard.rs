//! NSPasteboard (DIL's dil_clipboard_apple.mm): the general pasteboard by UTI, and what a
//! drag's pasteboard carries.

#![allow(clippy::undocumented_unsafe_blocks, unused_unsafe)]

use super::objc::{self, Bool, Id, msg};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::ffi::OsString;

fn general() -> Id {
    msg!(Id; objc::class(c"NSPasteboard"), "generalPasteboard")
}

/// The general pasteboard's change count: it moved when something else wrote to it.
pub fn change_count() -> isize {
    msg!(isize; general(), "changeCount")
}

/// The types (UTIs) on the general pasteboard.
pub fn types() -> Vec<String> {
    let _pool = objc::Pool::new();
    objc::array_items(msg!(Id; general(), "types")).into_iter().map(objc::string_of).collect()
}

pub(crate) fn string(pb: Id, uti: &str) -> Option<String> {
    let s: Id = msg!(Id; pb, "stringForType:", objc::ns_string(uti) => Id);
    (!s.is_null()).then(|| objc::string_of(s))
}

/// The general pasteboard's text.
pub fn read_string() -> Option<String> {
    let _pool = objc::Pool::new();
    string(general(), super::appkit::PB_STRING)
}

/// The bytes of one type.
pub fn read(uti: &str) -> Option<Vec<u8>> {
    let _pool = objc::Pool::new();
    let d: Id = msg!(Id; general(), "dataForType:", objc::ns_string(uti) => Id);
    if d.is_null() {
        return None;
    }
    let n: usize = msg!(usize; d, "length");
    let p: *const u8 = msg!(*const u8; d, "bytes");
    Some(if p.is_null() || n == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(p, n) }.to_vec() })
}

/// The local files on a pasteboard (file URLs), as paths.
pub(crate) fn file_paths(pb: Id) -> Vec<String> {
    let classes = objc::ns_array(&[objc::class(c"NSURL")]);
    let key = objc::ns_string("NSPasteboardURLReadingFileURLsOnlyKey");
    let yes: Id = msg!(Id; objc::class(c"NSNumber"), "numberWithBool:", objc::YES => Bool);
    let opts: Id = msg!(Id; objc::class(c"NSDictionary"), "dictionaryWithObject:forKey:", yes => Id, key => Id);
    let urls: Id = msg!(Id; pb, "readObjectsForClasses:options:", classes => Id, opts => Id);
    objc::array_items(urls).into_iter().map(|u| objc::string_of(msg!(Id; u, "path"))).collect()
}

/// Whether the general pasteboard has files, without reading them.
pub fn has_files() -> bool {
    let _pool = objc::Pool::new();
    let classes = objc::ns_array(&[objc::class(c"NSURL")]);
    let key = objc::ns_string("NSPasteboardURLReadingFileURLsOnlyKey");
    let yes: Id = msg!(Id; objc::class(c"NSNumber"), "numberWithBool:", objc::YES => Bool);
    let opts: Id = msg!(Id; objc::class(c"NSDictionary"), "dictionaryWithObject:forKey:", yes => Id, key => Id);
    objc::is(msg!(Bool; general(), "canReadObjectForClasses:options:", classes => Id, opts => Id))
}

/// Replaces what is on the general pasteboard with files, as the Finder leaves them; `mark`: a
/// type of the app's own put beside them ("1"). False: it was refused.
pub fn put_files(paths: &[OsString], mark: Option<&str>) -> bool {
    let _pool = objc::Pool::new();
    let urls: Vec<Id> = paths.iter().map(|p| super::workspace::url_of(p, false)).filter(|u| !u.is_null()).collect();
    if urls.is_empty() {
        return false;
    }
    let pb = general();
    msg!(isize; pb, "clearContents");
    if !objc::is(msg!(Bool; pb, "writeObjects:", objc::ns_array(&urls) => Id)) {
        return false;
    }
    if let Some(m) = mark {
        let t = objc::ns_string(m);
        let _: isize = msg!(isize; pb, "addTypes:owner:", objc::ns_array(&[t]) => Id, null_mut() => Id);
        let _: Bool = msg!(Bool; pb, "setString:forType:", objc::ns_string("1") => Id, t => Id);
    }
    true
}

/// The general pasteboard emptied.
pub fn clear() {
    let _pool = objc::Pool::new();
    msg!(isize; general(), "clearContents");
}

/// The general pasteboard's files.
pub fn read_files() -> Vec<String> {
    let _pool = objc::Pool::new();
    file_paths(general())
}

/// Replaces what is on the general pasteboard: `items` by UTI (text as a string), and the
/// files as file URLs.
pub fn write(items: &[(String, Vec<u8>)], files: &[String]) {
    let _pool = objc::Pool::new();
    let pb = general();
    msg!(isize; pb, "clearContents");
    let mut objects = Vec::new();
    if !items.is_empty() {
        let pi = objc::new_object(c"NSPasteboardItem");
        for (uti, data) in items {
            let t = objc::ns_string(uti);
            if uti == super::appkit::PB_STRING {
                msg!(Bool; pi.id(), "setString:forType:", objc::ns_string(&String::from_utf8_lossy(data)) => Id, t => Id);
            } else {
                let d: Id = msg!(Id; objc::class(c"NSData"), "dataWithBytes:length:", data.as_ptr().cast::<c_void>() => *const c_void, data.len() => usize);
                msg!(Bool; pi.id(), "setData:forType:", d => Id, t => Id);
            }
        }
        objects.push(objc::autorelease(objc::retain(pi.id())));
    }
    for f in files {
        let u: Id = msg!(Id; objc::class(c"NSURL"), "fileURLWithPath:", objc::ns_string(f) => Id);
        if !u.is_null() {
            objects.push(u);
        }
    }
    if !objects.is_empty() {
        msg!(Bool; pb, "writeObjects:", objc::ns_array(&objects) => Id);
    }
}

/// PNG bytes from TIFF bytes (what a screenshot puts on the pasteboard), through
/// NSBitmapImageRep.
pub fn tiff_to_png(tiff: &[u8]) -> Option<Vec<u8>> {
    let _pool = objc::Pool::new();
    let d: Id = msg!(Id; objc::class(c"NSData"), "dataWithBytes:length:", tiff.as_ptr().cast::<c_void>() => *const c_void, tiff.len() => usize);
    let rep: Id = msg!(Id; objc::class(c"NSBitmapImageRep"), "imageRepWithData:", d => Id);
    if rep.is_null() {
        return None;
    }
    // NSBitmapImageFileTypePNG = 4
    let png: Id = msg!(Id; rep, "representationUsingType:properties:", 4usize => usize, msg!(Id; objc::class(c"NSDictionary"), "dictionary") => Id);
    if png.is_null() {
        return None;
    }
    let n: usize = msg!(usize; png, "length");
    let p: *const u8 = msg!(*const u8; png, "bytes");
    (!p.is_null()).then(|| unsafe { core::slice::from_raw_parts(p, n) }.to_vec())
}

/// The UTI for a MIME type (UTType), None when the system knows none.
pub fn uti_for_mime(mime: &str) -> Option<String> {
    let _pool = objc::Pool::new();
    let cls = objc::class(c"UTType");
    if cls.is_null() {
        return None;
    }
    let t: Id = msg!(Id; cls, "typeWithMIMEType:", objc::ns_string(mime) => Id);
    (!t.is_null()).then(|| objc::string_of(msg!(Id; t, "identifier")))
}

/// The MIME type of a UTI, None when it has none.
pub fn mime_for_uti(uti: &str) -> Option<String> {
    let _pool = objc::Pool::new();
    let cls = objc::class(c"UTType");
    if cls.is_null() {
        return None;
    }
    let t: Id = msg!(Id; cls, "typeWithIdentifier:", objc::ns_string(uti) => Id);
    let m: Id = if t.is_null() { null_mut() } else { msg!(Id; t, "preferredMIMEType") };
    (!m.is_null()).then(|| objc::string_of(m))
}

#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {}
