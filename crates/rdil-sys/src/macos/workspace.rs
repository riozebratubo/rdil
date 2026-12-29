//! What the workspace knows of files: the applications that open one, a kind's name and
//! picture, Quick Look's picture of an item. An application is named by its bundle's path; a
//! kind by its uniform type ("public.png").

#![allow(clippy::undocumented_unsafe_blocks)]

use super::cf::{self, Cf};
use super::objc::{self, Bool, Id, NSRect, NSSize, array_items, msg, ns_array, ns_string, string_of};
use super::oneshot::{Descriptor, Literal, Waiter, block_for, take_waiter};
use core::ffi::{c_char, c_void};
use core::ptr::null_mut;
use std::ffi::{CStr, CString, OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// UTType and Quick Look, opened the first time one is asked: a program that asks neither does
/// not load them.
fn frameworks() -> bool {
    static HAVE: OnceLock<bool> = OnceLock::new();
    *HAVE.get_or_init(|| {
        [c"/System/Library/Frameworks/UniformTypeIdentifiers.framework/UniformTypeIdentifiers", c"/System/Library/Frameworks/QuickLookThumbnailing.framework/QuickLookThumbnailing"].iter().all(|f| {
            super::dl::Library::open(&[f]).map(super::dl::Library::leak).is_some()
        })
    })
}

fn workspace() -> Id {
    msg!(Id; objc::class(c"NSWorkspace"), "sharedWorkspace")
}

pub(super) fn url_of(path: &OsStr, folder: bool) -> Id {
    let Ok(p) = CString::new(path.as_bytes()) else { return null_mut() };
    msg!(Id; objc::class(c"NSURL"), "fileURLWithFileSystemRepresentation:isDirectory:relativeToURL:",
        p.as_ptr() => *const c_char, objc::yes(folder) => Bool, null_mut() => Id)
}

fn path_of(url: Id) -> Option<OsString> {
    let p: *const c_char = if url.is_null() { core::ptr::null() } else { msg!(*const c_char; url, "fileSystemRepresentation") };
    (!p.is_null()).then(|| OsStr::from_bytes(unsafe { CStr::from_ptr(p) }.to_bytes()).to_os_string())
}

/// An application as the Finder names it ("Preview", in the user's language).
fn name_of(app: Id) -> String {
    let fm: Id = msg!(Id; objc::class(c"NSFileManager"), "defaultManager");
    let path: Id = msg!(Id; app, "path");
    let name = string_of(msg!(Id; fm, "displayNameAtPath:", path => Id));
    match name.len().checked_sub(4).filter(|&n| name.is_char_boundary(n) && name[n..].eq_ignore_ascii_case(".app")) {
        Some(n) => name[..n].to_string(),
        None => name,
    }
}

/// An item as the Finder names it ("Macintosh HD" for "/"), "" when it is not there.
pub fn display_name(path: &OsStr) -> String {
    let _pool = objc::Pool::new();
    let fm: Id = msg!(Id; objc::class(c"NSFileManager"), "defaultManager");
    let url = url_of(path, true);
    let path: Id = if url.is_null() { null_mut() } else { msg!(Id; url, "path") };
    if path.is_null() { String::new() } else { string_of(msg!(Id; fm, "displayNameAtPath:", path => Id)) }
}

static VOLUMES: OnceLock<fn()> = OnceLock::new();
static VOLUMES_DESC: objc::BlockDescriptor = objc::BlockDescriptor::new(c"v@?@");
static VOLUMES_BLOCK: objc::GlobalBlock = objc::GlobalBlock::new(volumes_said as *const c_void, &VOLUMES_DESC);

/// `^(NSNotification*)`
extern "C" fn volumes_said(_block: *const c_void, _note: Id) {
    if let Some(f) = VOLUMES.get() {
        f();
    }
}

/// `f` is called, on the main thread, each time a volume was mounted, let go or renamed. Once
/// a process; main thread.
pub fn on_volumes(f: fn()) {
    if VOLUMES.set(f).is_err() {
        return;
    }
    let _pool = objc::Pool::new();
    let center: Id = msg!(Id; workspace(), "notificationCenter");
    for n in ["NSWorkspaceDidMountNotification", "NSWorkspaceDidUnmountNotification", "NSWorkspaceDidRenameVolumeNotification"] {
        let _: Id = msg!(Id; center, "addObserverForName:object:queue:usingBlock:", ns_string(n) => Id, null_mut() => Id, null_mut() => Id, VOLUMES_BLOCK.as_id() => Id);
    }
}

fn add(out: &mut Vec<(OsString, String)>, app: Id) {
    let Some(id) = path_of(app).filter(|p| !out.iter().any(|a| a.0 == *p)) else { return };
    let name = name_of(app);
    if !name.is_empty() {
        out.push((id, name));
    }
}

/// The applications that open the item (its path, its name), the one the system opens it with
/// first; `most` at most.
pub fn apps_for(path: &OsStr, folder: bool, most: usize) -> Vec<(OsString, String)> {
    let _pool = objc::Pool::new();
    let mut out = Vec::new();
    let url = url_of(path, folder);
    if url.is_null() {
        return out;
    }
    let first: Id = msg!(Id; workspace(), "URLForApplicationToOpenURL:", url => Id);
    if !first.is_null() {
        add(&mut out, first);
    }
    for app in array_items(msg!(Id; workspace(), "URLsForApplicationsToOpenURL:", url => Id)) {
        if out.len() >= most {
            break;
        }
        add(&mut out, app);
    }
    out
}

/// Every application in the folders the system keeps them in.
pub fn all_apps() -> Vec<(OsString, String)> {
    const APPLICATIONS: usize = 1;
    const USER_LOCAL_SYSTEM: usize = 1 | 2 | 8;
    const SKIP_HIDDEN: usize = 4;
    let _pool = objc::Pool::new();
    let mut out = Vec::new();
    let fm: Id = msg!(Id; objc::class(c"NSFileManager"), "defaultManager");
    let mut dirs = array_items(msg!(Id; fm, "URLsForDirectory:inDomains:", APPLICATIONS => usize, USER_LOCAL_SYSTEM => usize));
    dirs.push(url_of(OsStr::new("/System/Applications"), true));
    dirs.push(url_of(OsStr::new("/System/Library/CoreServices/Applications"), true));
    let items_in = |dir: Id| array_items(msg!(Id; fm, "contentsOfDirectoryAtURL:includingPropertiesForKeys:options:error:", dir => Id, null_mut() => Id, SKIP_HIDDEN => usize, null_mut::<Id>() => *mut Id));
    let is_app = |item: Id| string_of(msg!(Id; item, "pathExtension")).eq_ignore_ascii_case("app");
    for dir in dirs {
        for item in items_in(dir) {
            if is_app(item) {
                add(&mut out, item);
            } else if path_of(item).is_some_and(|p| std::path::Path::new(&p).is_dir()) {
                // (one folder down too: Utilities, a suite's own folder)
                for app in items_in(item).into_iter().filter(|&i| is_app(i)) {
                    add(&mut out, app);
                }
            }
        }
    }
    out
}

// ---- answered later ----

static ERROR_DESC: Descriptor = Descriptor::new(c"v@?@");
static TWO_DESC: Descriptor = Descriptor::new(c"v@?@@");

fn said(error: Id) -> Result<(), String> {
    if error.is_null() { Ok(()) } else { Err(string_of(msg!(Id; error, "localizedDescription"))) }
}

/// `^(NSError*)`
extern "C" fn on_error(block: *const Literal, error: Id) {
    // SAFETY: a literal of block_for with a Waiter of this type, called once.
    unsafe { take_waiter::<Result<(), String>>(block) }.set(said(error));
}

/// `^(NSRunningApplication*, NSError*)`
extern "C" fn on_opened(block: *const Literal, _app: Id, error: Id) {
    on_error(block, error);
}

type Work = Box<dyn FnOnce(&Arc<Waiter<Result<(), String>>>) + Send>;

/// `work` on the main queue, which is to answer the waiter: waited for as long as `most` (what
/// has not answered by then is taken for done; on the main thread itself nothing is waited for).
fn on_main(most: Duration, work: Work) -> Result<(), String> {
    type Both = (Work, Arc<Waiter<Result<(), String>>>);
    extern "C" fn run(ctx: *mut c_void) {
        // SAFETY: the Box made below, taken once.
        let (work, waiter) = *unsafe { Box::from_raw(ctx.cast::<Both>()) };
        let _pool = objc::Pool::new();
        work(&waiter);
    }
    let waiter: Arc<Waiter<Result<(), String>>> = Arc::default();
    let both: Box<Both> = Box::new((work, waiter.clone()));
    cf::main_async(run, Box::into_raw(both) as usize);
    if objc::is(msg!(Bool; objc::class(c"NSThread"), "isMainThread")) {
        return Ok(());
    }
    waiter.wait(Some(most)).unwrap_or(Ok(()))
}

/// `paths` opened with the application at `app`. Err: what the system said ("" nothing).
pub fn open_with(app: &OsStr, paths: &[OsString]) -> Result<(), String> {
    let (app, paths) = (app.to_os_string(), paths.to_vec());
    on_main(
        Duration::from_secs(5),
        Box::new(move |w| {
            let urls: Vec<Id> = paths.iter().map(|p| url_of(p, std::path::Path::new(p).is_dir())).filter(|u| !u.is_null()).collect();
            let conf: Id = msg!(Id; objc::class(c"NSWorkspaceOpenConfiguration"), "configuration");
            let block = block_for(on_opened as *const c_void, &TWO_DESC, w);
            msg!((); workspace(), "openURLs:withApplicationAtURL:configuration:completionHandler:",
                ns_array(&urls) => Id, url_of(&app, true) => Id, conf => Id, (&block as *const Literal) as Id => Id);
        }),
    )
}

/// The application at `app` made the one the system opens `kind` with. (It may ask the user.)
pub fn set_default(kind: &str, app: &OsStr) -> Result<(), String> {
    if type_named(kind).is_null() {
        return Err("this kind of file has no name the system knows it by".into());
    }
    let (kind, app) = (kind.to_string(), app.to_os_string());
    on_main(
        Duration::from_secs(30),
        Box::new(move |w| {
            let block = block_for(on_error as *const c_void, &ERROR_DESC, w);
            msg!((); workspace(), "setDefaultApplicationAtURL:toOpenContentType:completionHandler:",
                url_of(&app, true) => Id, type_named(&kind) => Id, (&block as *const Literal) as Id => Id);
        }),
    )
}

/// The file opened as the Finder opens it, in front.
pub fn open(path: &OsStr, folder: bool) {
    let path = path.to_os_string();
    let _ = on_main(
        Duration::ZERO,
        Box::new(move |w| {
            let url = url_of(&path, folder);
            if !url.is_null() {
                msg!(Bool; workspace(), "openURL:", url => Id);
            }
            w.set(Ok(()));
        }),
    );
}

// ---- kinds ----

fn uttype() -> objc::Class {
    if frameworks() { objc::class(c"UTType") } else { null_mut() }
}

fn type_named(kind: &str) -> Id {
    if kind.is_empty() { null_mut() } else { msg!(Id; uttype(), "typeWithIdentifier:", ns_string(kind) => Id) }
}

/// The kind files of this extension ("png") are of; null for none.
fn type_of_ext(ext: &str) -> Id {
    if ext.is_empty() { null_mut() } else { msg!(Id; uttype(), "typeWithFilenameExtension:", ns_string(ext) => Id) }
}

/// One the system made up for an extension it does not know.
fn made_up(t: Id) -> bool {
    objc::is(msg!(Bool; t, "isDynamic"))
}

/// The item's kind: by what the system knows of the item itself, else by its name's extension.
/// "" for one that has no name of its own.
pub fn kind_of(path: &OsStr, folder: bool) -> String {
    let _pool = objc::Pool::new();
    let url = url_of(path, folder);
    if url.is_null() || !frameworks() {
        return String::new();
    }
    let mut t: Id = null_mut();
    let got: Bool = msg!(Bool; url, "getResourceValue:forKey:error:", &mut t as *mut Id => *mut Id, ns_string("NSURLContentTypeKey") => Id, null_mut::<Id>() => *mut Id);
    if !objc::is(got) || t.is_null() {
        let ext = string_of(msg!(Id; url, "pathExtension"));
        t = if ext.is_empty() { type_named(if folder { "public.folder" } else { "public.data" }) } else { type_of_ext(&ext) };
    }
    if t.is_null() || made_up(t) { String::new() } else { string_of(msg!(Id; t, "identifier")) }
}

/// What the system calls a kind, with a capital ("PNG image"); "" when unsaid.
pub fn kind_name(kind: &str) -> String {
    let _pool = objc::Pool::new();
    words(type_named(kind))
}

/// ...and the kind files of this extension are of.
pub fn kind_name_of_ext(ext: &str) -> String {
    let _pool = objc::Pool::new();
    let t = type_of_ext(ext);
    if t.is_null() || made_up(t) { String::new() } else { words(t) }
}

fn words(t: Id) -> String {
    if t.is_null() {
        return String::new();
    }
    // (the system writes "folder", "text document")
    let said = string_of(msg!(Id; t, "localizedDescription"));
    let mut c = said.chars();
    c.next().map_or(String::new(), |first| first.to_uppercase().chain(c).collect())
}

/// Whether a folder with this extension ("app") is one the system shows as a single item.
pub fn is_package(ext: &str) -> bool {
    let _pool = objc::Pool::new();
    let folder = type_named("public.directory");
    if ext.is_empty() || folder.is_null() {
        return false;
    }
    let t: Id = msg!(Id; uttype(), "typeWithFilenameExtension:conformingToType:", ns_string(ext) => Id, folder => Id);
    !t.is_null() && !made_up(t) && objc::is(msg!(Bool; t, "conformsToType:", type_named("com.apple.package") => Id))
}

// ---- pictures ----

/// Straight RGBA, its width and height.
pub type Picture = (Vec<u8>, i32, i32);

/// Whose icon.
#[derive(Clone, Copy, Debug)]
pub enum Whose<'a> {
    Folder,
    /// a file of this extension ("png"; "" for one with none)
    Ext(&'a str),
    Item(&'a OsStr),
}

/// The icon at `want` pixels: the drawing of it the system has nearest that size.
pub fn icon(whose: Whose, want: i32) -> Option<Picture> {
    let _pool = objc::Pool::new();
    let icon: Id = match whose {
        Whose::Item(p) => {
            let path: Id = msg!(Id; url_of(p, false), "path");
            msg!(Id; workspace(), "iconForFile:", path => Id)
        }
        _ => {
            let t = match whose {
                Whose::Ext(e) => Some(type_of_ext(e)).filter(|t| !t.is_null()).unwrap_or_else(|| type_named("public.data")),
                _ => type_named("public.folder"),
            };
            if t.is_null() {
                return None;
            }
            msg!(Id; workspace(), "iconForContentType:", t => Id)
        }
    };
    if icon.is_null() {
        return None;
    }
    let mut r = NSRect::new(0.0, 0.0, f64::from(want), f64::from(want));
    let image: Id = msg!(Id; icon, "CGImageForProposedRect:context:hints:", &mut r as *mut NSRect => *mut NSRect, null_mut() => Id, null_mut() => Id);
    super::imageio::pixels_of(image.cast_const().cast(), want.max(1) as usize)
}

/// A CGImage of the caller's.
struct Kept(Cf);
// SAFETY: a CGImage is immutable, and is retained and released from any thread.
unsafe impl Send for Kept {}

/// `^(QLThumbnailRepresentation*, NSError*)`
extern "C" fn on_thumbnail(block: *const Literal, made: Id, _error: Id) {
    // SAFETY: a literal of block_for with a Waiter of this type, called once.
    let w = unsafe { take_waiter::<Option<Kept>>(block) };
    let image: *const c_void = if made.is_null() { core::ptr::null() } else { msg!(*const c_void; made, "CGImage") };
    w.set((!image.is_null()).then(|| Kept(Cf(unsafe { cf::CFRetain(image) }))));
}

/// Quick Look's picture of the file (a picture, a video's frame, a document's first page),
/// fitted into `want` pixels; waited for, ten seconds at most (its makers run in processes of
/// their own). Not on the main thread.
pub fn thumbnail(path: &OsStr, want: i32) -> Option<Picture> {
    const THUMBNAIL: usize = 1 << 2;
    let _pool = objc::Pool::new();
    let url = url_of(path, false);
    if url.is_null() || !frameworks() {
        return None;
    }
    let side = f64::from(want.max(1));
    let a: Id = msg!(Id; objc::class(c"QLThumbnailGenerationRequest"), "alloc");
    let ask = objc::Obj(msg!(Id; a, "initWithFileAtURL:size:scale:representationTypes:",
        url => Id, NSSize { w: side, h: side } => NSSize, 1.0f64 => f64, THUMBNAIL => usize));
    if ask.is_null() {
        return None;
    }
    let maker: Id = msg!(Id; objc::class(c"QLThumbnailGenerator"), "sharedGenerator");
    let w: Arc<Waiter<Option<Kept>>> = Arc::default();
    let block = block_for(on_thumbnail as *const c_void, &TWO_DESC, &w);
    msg!((); maker, "generateBestRepresentationForRequest:completionHandler:", ask.id() => Id, (&block as *const Literal) as Id => Id);
    match w.wait(Some(Duration::from_secs(10))) {
        Some(image) => super::imageio::pixels_of(image?.0.0, want.max(1) as usize),
        None => {
            msg!((); maker, "cancelRequest:", ask.id() => Id);
            None
        }
    }
}
