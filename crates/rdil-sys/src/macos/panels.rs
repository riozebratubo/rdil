//! The file, save and folder pickers (DIL's dil_platform_macos.mm): NSOpenPanel and
//! NSSavePanel as sheets on the window, answered later through [`Event::Picked`].
//!
//! One picker at a time: the sheet's completion block is a global one, and the panel and
//! its ticket wait here for it.

#![allow(clippy::undocumented_unsafe_blocks, unused_unsafe)]

use super::appkit::{self, Event, ViewId};
use super::objc::{self, Bool, Id, Obj, msg};
use core::ffi::c_void;
use std::cell::RefCell;

thread_local! {
    static PENDING: RefCell<Option<(Obj, u32, bool)>> = const { RefCell::new(None) };
}

/// What a picker shows.
#[derive(Clone, Debug, Default)]
pub struct PanelSpec {
    pub title: String,
    /// file name extensions (no dot); empty: any file
    pub extensions: Vec<String>,
    pub multiple: bool,
    /// a save panel's suggested name
    pub name: String,
    /// the folder it opens in; empty: where it last was
    pub folder: String,
    /// the word on the button that takes the choice; empty: the panel's own
    pub accept: String,
}

/// Where a panel opens and what its button says, as the spec asks.
fn place(p: Id, spec: &PanelSpec) {
    if !spec.folder.is_empty() {
        let u: Id = msg!(Id; objc::class(c"NSURL"), "fileURLWithPath:isDirectory:", objc::ns_string(&spec.folder) => Id, objc::YES => Bool);
        if !u.is_null() {
            msg!((); p, "setDirectoryURL:", u => Id);
        }
    }
    if !spec.accept.is_empty() {
        msg!((); p, "setPrompt:", objc::ns_string(&spec.accept) => Id);
    }
}

static DESC: objc::BlockDescriptor = objc::BlockDescriptor::new(c"v@?q");
static DONE: objc::GlobalBlock = objc::GlobalBlock::new(done as *const c_void, &DESC);

extern "C" fn done(_: *mut c_void, response: isize) {
    let Some((panel, ticket, save)) = PENDING.with(|p| p.borrow_mut().take()) else { return };
    let mut paths = Vec::new();
    // NSModalResponseOK
    if response == 1 {
        if save {
            let u: Id = msg!(Id; panel.id(), "URL");
            if !u.is_null() {
                paths.push(objc::string_of(msg!(Id; u, "path")));
            }
        } else {
            for u in objc::array_items(msg!(Id; panel.id(), "URLs")) {
                paths.push(objc::string_of(msg!(Id; u, "path")));
            }
        }
    }
    appkit::push_event(Event::Picked { ticket, paths });
}

fn content_types(exts: &[String]) -> Id {
    let cls = objc::class(c"UTType");
    let types: Vec<Id> = exts.iter().filter(|e| *e != "*").map(|e| msg!(Id; cls, "typeWithFilenameExtension:", objc::ns_string(e) => Id)).filter(|t| !t.is_null()).collect();
    objc::ns_array(&types)
}

fn begin(panel: Id, ticket: u32, save: bool, over: ViewId) -> bool {
    if PENDING.with(|p| p.borrow().is_some()) {
        return false;
    }
    PENDING.with(|p| *p.borrow_mut() = Some((Obj::retain(panel), ticket, save)));
    let (w, _) = appkit::native(over);
    if w.is_null() {
        msg!((); panel, "beginWithCompletionHandler:", DONE.as_id() => Id);
    } else {
        msg!((); panel, "beginSheetModalForWindow:completionHandler:", w => Id, DONE.as_id() => Id);
    }
    true
}

/// An open panel for files (`folders` false) or a folder, as a sheet on `over`.
pub fn open(spec: &PanelSpec, folders: bool, ticket: u32, over: ViewId) -> bool {
    let _pool = objc::Pool::new();
    let p: Id = msg!(Id; objc::class(c"NSOpenPanel"), "openPanel");
    if p.is_null() {
        return false;
    }
    msg!((); p, "setCanChooseFiles:", objc::yes(!folders) => Bool);
    msg!((); p, "setCanChooseDirectories:", objc::yes(folders) => Bool);
    msg!((); p, "setCanCreateDirectories:", objc::yes(folders) => Bool);
    msg!((); p, "setAllowsMultipleSelection:", objc::yes(spec.multiple && !folders) => Bool);
    if !spec.title.is_empty() {
        msg!((); p, "setMessage:", objc::ns_string(&spec.title) => Id);
    }
    if !folders && !spec.extensions.is_empty() && !spec.extensions.iter().any(|e| e == "*") {
        msg!((); p, "setAllowedContentTypes:", content_types(&spec.extensions) => Id);
    }
    place(p, spec);
    begin(p, ticket, false, over)
}

/// A save panel, as a sheet on `over`.
pub fn save(spec: &PanelSpec, ticket: u32, over: ViewId) -> bool {
    let _pool = objc::Pool::new();
    let p: Id = msg!(Id; objc::class(c"NSSavePanel"), "savePanel");
    if p.is_null() {
        return false;
    }
    msg!((); p, "setCanCreateDirectories:", objc::YES => Bool);
    if !spec.title.is_empty() {
        msg!((); p, "setMessage:", objc::ns_string(&spec.title) => Id);
    }
    if !spec.name.is_empty() {
        msg!((); p, "setNameFieldStringValue:", objc::ns_string(&spec.name) => Id);
    }
    if !spec.extensions.is_empty() && !spec.extensions.iter().any(|e| e == "*") {
        msg!((); p, "setAllowedContentTypes:", content_types(&spec.extensions) => Id);
    }
    place(p, spec);
    begin(p, ticket, true, over)
}
