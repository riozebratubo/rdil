//! The Windows shell's items (an app's shellfolder.cpp and bin.cpp, D95): a place named by its
//! parsing name ("::{20D04FE0-...}" This PC, a drive, a phone), its display name, parent,
//! attributes and properties, its children read in batches; several items as one array, to
//! run a context-menu verb on ("undelete") or delete through IFileOperation; the Recycle Bin
//! emptied. Slots and IIDs as the SDK's ShObjIdl_core.h has them.
//!
//! Every object here is used on the thread that made it (an apartment of its own: callers
//! hold a com::Apartment).

use crate::com::{Com, Guid, Hresult, Obj, slot};
use crate::d3d11::Hwnd;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHCreateItemFromParsingName(path: *const u16, bc: Obj, iid: *const Guid, out: *mut Obj) -> Hresult;
    fn SHGetIDListFromObject(unk: Obj, out: *mut *mut c_void) -> Hresult;
    fn SHCreateShellItemArrayFromIDLists(n: u32, ids: *const *mut c_void, out: *mut Obj) -> Hresult;
    fn SHEmptyRecycleBinW(owner: *mut c_void, root: *const u16, flags: u32) -> i32;
    fn SHCreateItemFromIDList(id: *const c_void, iid: *const Guid, out: *mut Obj) -> Hresult;
    fn ILGetSize(id: *const c_void) -> u32;
}

#[link(name = "propsys")]
unsafe extern "system" {
    fn PSGetPropertyKeyFromName(name: *const u16, key: *mut PropKey) -> Hresult;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(p: *mut c_void);
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreatePopupMenu() -> *mut c_void;
    fn DestroyMenu(m: *mut c_void) -> i32;
}

const IID_SHELL_ITEM: Guid = Guid(0x4382_6d1e, 0xe718, 0x42ee, [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe]);
const IID_SHELL_ITEM2: Guid = Guid(0x7e9f_b0d3, 0x919f, 0x4307, [0xab, 0x2e, 0x9b, 0x18, 0x60, 0x31, 0x0c, 0x93]);
const IID_ENUM_SHELL_ITEMS: Guid = Guid(0x7062_9033, 0xe363, 0x4a28, [0xa5, 0x67, 0x0d, 0xb7, 0x80, 0x06, 0xe6, 0xd7]);
const IID_CONTEXT_MENU: Guid = Guid(0x0002_14e4, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_FILE_OPERATION: Guid = Guid(0x947a_ab5f, 0x0a5c, 0x4c13, [0xb4, 0xd6, 0x4b, 0xf7, 0x83, 0x6f, 0xc9, 0xf8]);
const CLSID_FILE_OPERATION: Guid = Guid(0x3ad0_5575, 0x8857, 0x4850, [0x92, 0x77, 0x11, 0xb8, 0x5b, 0xdb, 0x8e, 0x09]);
const BHID_ENUM_ITEMS: Guid = Guid(0x94f6_0519, 0x2850, 0x4924, [0xaa, 0x5a, 0xd1, 0x5e, 0x84, 0x86, 0x80, 0x39]);
const BHID_SFUI_OBJECT: Guid = Guid(0x3981_e225, 0xf559, 0x11d3, [0x8e, 0x3a, 0x00, 0xc0, 0x4f, 0x68, 0x37, 0xd5]);

/// SIGDN_NORMALDISPLAY, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH.
pub const SIGDN_NORMAL: u32 = 0;
pub const SIGDN_PARSING: u32 = 0x8002_8000;
pub const SIGDN_FILESYSPATH: u32 = 0x8005_8000;
/// SFGAO_*.
pub const SFGAO_FOLDER: u32 = 0x2000_0000;
pub const SFGAO_STREAM: u32 = 0x0040_0000;
pub const SFGAO_HIDDEN: u32 = 0x0008_0000;
/// FOF_* for IFileOperation::SetOperationFlags.
pub const FOF_SILENT: u32 = 0x4;
pub const FOF_NOCONFIRMATION: u32 = 0x10;
pub const FOF_NOERRORUI: u32 = 0x400;
pub const FOF_ALLOWUNDO: u32 = 0x40;
pub const FOF_NOCONFIRMMKDIR: u32 = 0x200;
pub const FOFX_ADDUNDORECORD: u32 = 0x2000_0000;

/// A PROPERTYKEY.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PropKey {
    pub fmtid: Guid,
    pub pid: u32,
}

const SYSTEM: Guid = Guid(0xB725_F130, 0x47EF, 0x101A, [0xA5, 0xF1, 0x02, 0x60, 0x8C, 0x9E, 0xEB, 0xAC]);
/// System.Size, System.DateModified, System.ItemTypeText, System.ItemNameDisplay.
pub const KEY_SIZE: PropKey = PropKey { fmtid: SYSTEM, pid: 12 };
pub const KEY_MODIFIED: PropKey = PropKey { fmtid: SYSTEM, pid: 14 };
pub const KEY_TYPE_TEXT: PropKey = PropKey { fmtid: SYSTEM, pid: 4 };
pub const KEY_NAME_DISPLAY: PropKey = PropKey { fmtid: SYSTEM, pid: 10 };

fn wz(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// A CoTaskMem wide string, taken and freed.
fn take(p: *mut u16) -> Option<OsString> {
    if p.is_null() {
        return None;
    }
    // SAFETY: a NUL-terminated CoTaskMem string, read to its NUL and freed once.
    unsafe {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        let out = OsString::from_wide(core::slice::from_raw_parts(p, n));
        CoTaskMemFree(p as *mut c_void);
        Some(out)
    }
}

/// A property key by its canonical name ("System.Recycle.DeletedFrom").
pub fn prop_key_by_name(name: &str) -> Option<PropKey> {
    let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut k = PropKey::default();
    // SAFETY: a NUL-terminated name and a key to fill.
    (unsafe { PSGetPropertyKeyFromName(w.as_ptr(), &mut k) } >= 0).then_some(k)
}

/// An IShellItem (and its IShellItem2, for properties, when it has one).
pub struct ShellItem {
    item: Com,
    item2: Option<Com>,
}

type Qi = unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult;

impl ShellItem {
    fn wrap(item: Com) -> ShellItem {
        let mut p = null_mut();
        // SAFETY: QueryInterface (slot 0) for IShellItem2.
        let hr = unsafe { slot::<Qi>(item.0, 0)(item.0, &IID_SHELL_ITEM2, &mut p) };
        ShellItem { item, item2: Com::made(hr, p).ok() }
    }

    /// The place `path` names ("::{...}", "C:\", a parsing name the shell gave).
    pub fn from_parsing(path: &OsStr) -> Option<ShellItem> {
        let w = wz(path);
        let mut p = null_mut();
        // SAFETY: a NUL-terminated name; an IShellItem ours.
        let hr = unsafe { SHCreateItemFromParsingName(w.as_ptr(), null_mut(), &IID_SHELL_ITEM, &mut p) };
        Com::made(hr, p).ok().map(ShellItem::wrap)
    }

    /// The item of an ID list (bytes as id_list() gives them).
    pub fn from_id_list(id: &[u8]) -> Option<ShellItem> {
        if id.len() < 2 {
            return None;
        }
        let mut p = null_mut();
        // SAFETY: an ID list's bytes (they end with their two zero bytes, as id_list() keeps
        // them); an IShellItem ours.
        let hr = unsafe { SHCreateItemFromIDList(id.as_ptr() as *const c_void, &IID_SHELL_ITEM, &mut p) };
        Com::made(hr, p).ok().map(ShellItem::wrap)
    }

    /// Its ID list's bytes (what names an item in the Recycle Bin); empty for none.
    pub fn id_list(&self) -> Vec<u8> {
        let mut id = null_mut();
        // SAFETY: an ID list ours, its ILGetSize bytes copied, freed once.
        unsafe {
            if SHGetIDListFromObject(self.item.0, &mut id) < 0 || id.is_null() {
                return Vec::new();
            }
            let n = ILGetSize(id) as usize;
            let out = core::slice::from_raw_parts(id as *const u8, n).to_vec();
            CoTaskMemFree(id);
            out
        }
    }

    /// One the system lends a callback, with one more count of ours.
    fn lent(p: Obj) -> Option<ShellItem> {
        // SAFETY: the system's live object for the call (or null: None).
        unsafe { Com::borrowed(p) }.map(ShellItem::wrap)
    }

    /// GetDisplayName with a SIGDN_* form.
    pub fn display_name(&self, sigdn: u32) -> Option<OsString> {
        let mut p = null_mut::<u16>();
        // SAFETY: GetDisplayName (slot 5): a CoTaskMem string ours.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut *mut u16) -> Hresult>(self.item.0, 5)(self.item.0, sigdn, &mut p) };
        if hr < 0 { None } else { take(p) }
    }

    /// The place above it; None at the desktop (or when the shell will not say).
    pub fn parent(&self) -> Option<ShellItem> {
        let mut p = null_mut();
        // SAFETY: GetParent (slot 4).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj) -> Hresult>(self.item.0, 4)(self.item.0, &mut p) };
        Com::made(hr, p).ok().map(ShellItem::wrap)
    }

    /// Its SFGAO_* attributes among `mask`.
    pub fn attributes(&self, mask: u32) -> u32 {
        let mut out = 0u32;
        // SAFETY: GetAttributes (slot 6).
        unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut u32) -> Hresult>(self.item.0, 6)(self.item.0, mask, &mut out) };
        out
    }

    /// What it holds, read in batches. Err: it cannot be listed (E_ACCESSDENIED...).
    pub fn children(&self) -> Result<Children, Hresult> {
        let mut p = null_mut();
        // SAFETY: BindToHandler (slot 3): no bind context, BHID_EnumItems, IEnumShellItems.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const Guid, *const Guid, *mut Obj) -> Hresult>(self.item.0, 3)(self.item.0, null_mut(), &BHID_ENUM_ITEMS, &IID_ENUM_SHELL_ITEMS, &mut p) };
        Ok(Children { e: Com::made(hr, p)?, batch: Vec::new(), more: true })
    }

    /// A text property (IShellItem2::GetString).
    pub fn string(&self, key: &PropKey) -> Option<OsString> {
        let i2 = self.item2.as_ref()?;
        let mut p = null_mut::<u16>();
        // SAFETY: GetString (slot 17): a CoTaskMem string ours.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const PropKey, *mut *mut u16) -> Hresult>(i2.0, 17)(i2.0, key, &mut p) };
        if hr < 0 { None } else { take(p) }
    }

    /// A number property (IShellItem2::GetUInt64).
    pub fn u64(&self, key: &PropKey) -> Option<u64> {
        let i2 = self.item2.as_ref()?;
        let mut v = 0u64;
        // SAFETY: GetUInt64 (slot 19).
        (unsafe { slot::<unsafe extern "system" fn(Obj, *const PropKey, *mut u64) -> Hresult>(i2.0, 19)(i2.0, key, &mut v) } >= 0).then_some(v)
    }

    /// A time property (IShellItem2::GetFileTime): FILETIME ticks.
    pub fn filetime(&self, key: &PropKey) -> Option<u64> {
        let i2 = self.item2.as_ref()?;
        let mut v = 0u64;
        // SAFETY: GetFileTime (slot 15): a FILETIME (two DWORDs, written as one u64).
        (unsafe { slot::<unsafe extern "system" fn(Obj, *const PropKey, *mut u64) -> Hresult>(i2.0, 15)(i2.0, key, &mut v) } >= 0).then_some(v)
    }
}

/// A place's items, read 64 a call.
pub struct Children {
    e: Com,
    batch: Vec<ShellItem>,
    more: bool,
}

impl Iterator for Children {
    type Item = ShellItem;

    fn next(&mut self) -> Option<ShellItem> {
        if self.batch.is_empty() && self.more {
            let mut got = [null_mut::<c_void>(); 64];
            let mut n = 0u32;
            // SAFETY: IEnumShellItems::Next (slot 3): up to 64 references ours.
            let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut Obj, *mut u32) -> Hresult>(self.e.0, 3)(self.e.0, 64, got.as_mut_ptr(), &mut n) };
            self.more = hr == 0; // (S_FALSE: these were the last)
            let n = if hr < 0 { 0 } else { (n as usize).min(64) };
            self.batch = got[..n].iter().rev().filter(|p| !p.is_null()).map(|&p| ShellItem::wrap(Com(p))).collect();
            if n == 0 {
                self.more = false;
            }
        }
        self.batch.pop()
    }
}

/// Several items as one IShellItemArray.
pub struct ShellItems(Com);

impl ShellItems {
    /// The array of `items` (by their ID lists). None for none.
    pub fn of(items: &[&ShellItem]) -> Option<ShellItems> {
        let mut ids: Vec<*mut c_void> = Vec::new();
        for it in items {
            let mut id = null_mut();
            // SAFETY: the item's ID list, CoTaskMem ours (freed below).
            if unsafe { SHGetIDListFromObject(it.item.0, &mut id) } >= 0 && !id.is_null() {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            return None;
        }
        let mut p = null_mut();
        // SAFETY: the ID lists, as many as said; an array ours.
        let hr = unsafe { SHCreateShellItemArrayFromIDLists(ids.len() as u32, ids.as_ptr(), &mut p) };
        for id in ids {
            // SAFETY: each freed once.
            unsafe { CoTaskMemFree(id) };
        }
        Com::made(hr, p).ok().map(ShellItems)
    }

    /// A verb of their context menu run ("undelete": the Recycle Bin's Restore), the shell's
    /// questions owned by `owner`. Whether it could be asked.
    pub fn invoke_verb(&self, owner: Hwnd, verb: &str) -> bool {
        let mut p = null_mut();
        // SAFETY: IShellItemArray::BindToHandler (slot 3): BHID_SFUIObject, IContextMenu.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const Guid, *const Guid, *mut Obj) -> Hresult>(self.0.0, 3)(self.0.0, null_mut(), &BHID_SFUI_OBJECT, &IID_CONTEXT_MENU, &mut p) };
        let Ok(menu) = Com::made(hr, p) else { return false };
        // SAFETY: a popup menu of ours, destroyed below.
        let m = unsafe { CreatePopupMenu() };
        if m.is_null() {
            return false;
        }
        // SAFETY: QueryContextMenu (slot 3): the menu, first index, id range, CMF_NORMAL.
        let ok = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void, u32, u32, u32, u32) -> Hresult>(menu.0, 3)(menu.0, m, 0, 1, 0x7FFF, 0) } >= 0;
        let mut invoked = false;
        if ok {
            let v: Vec<u8> = verb.bytes().chain(Some(0)).collect();
            // CMINVOKECOMMANDINFO: cbSize, fMask, hwnd, lpVerb, lpParameters, lpDirectory,
            // nShow, dwHotKey, hIcon (56 bytes on 64-bit)
            #[repr(C)]
            struct Invoke {
                size: u32,
                mask: u32,
                hwnd: isize,
                verb: *const u8,
                params: *const u8,
                dir: *const u8,
                show: i32,
                hotkey: u32,
                icon: isize,
            }
            let ci = Invoke { size: core::mem::size_of::<Invoke>() as u32, mask: 0, hwnd: owner.0, verb: v.as_ptr(), params: null(), dir: null(), show: 1, hotkey: 0, icon: 0 };
            // SAFETY: InvokeCommand (slot 4) with a filled CMINVOKECOMMANDINFO.
            invoked = unsafe { slot::<unsafe extern "system" fn(Obj, *const Invoke) -> Hresult>(menu.0, 4)(menu.0, &ci) } >= 0;
        }
        // SAFETY: the menu made above.
        unsafe { DestroyMenu(m) };
        invoked
    }

    /// Deleted through IFileOperation (FOF_* `flags`; the Recycle Bin's items: for good).
    /// Ok(true) when nothing was aborted.
    pub fn delete(&self, owner: Hwnd, flags: u32) -> Result<bool, Hresult> {
        let op = FileOperation::new(flags, owner)?;
        // SAFETY: DeleteItems (slot 19) with our array.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj) -> Hresult>(op.0.0, 19)(op.0.0, self.0.0) };
        if hr < 0 {
            return Err(hr);
        }
        op.perform()
    }
}

/// The shell's own file engine (IFileOperation): operations queued, then performed at once,
/// its questions and progress owned by `owner`.
pub struct FileOperation(Com);

impl FileOperation {
    /// With FOF_* / FOFX_* `flags`.
    pub fn new(flags: u32, owner: Hwnd) -> Result<FileOperation, Hresult> {
        let op = Com::create(&CLSID_FILE_OPERATION, &IID_FILE_OPERATION, false)?;
        // SAFETY: SetOperationFlags (slot 5), SetOwnerWindow (slot 9).
        unsafe {
            slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(op.0, 5)(op.0, flags);
            if owner.0 != 0 {
                slot::<unsafe extern "system" fn(Obj, isize) -> Hresult>(op.0, 9)(op.0, owner.0);
            }
        }
        Ok(FileOperation(op))
    }

    /// A new item called `name` in `dir` (FILE_ATTRIBUTE_DIRECTORY: a folder), queued.
    pub fn new_item(&self, dir: &ShellItem, attrs: u32, name: &OsStr) -> Hresult {
        let w = wz(name);
        // SAFETY: NewItem (slot 20): the folder, attributes, a NUL-terminated name, no template,
        // no sink.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u32, *const u16, *const u16, Obj) -> Hresult>(self.0.0, 20)(self.0.0, dir.item.0, attrs, w.as_ptr(), null(), null_mut()) }
    }

    /// `item` renamed to `name`, queued.
    pub fn rename_item(&self, item: &ShellItem, name: &OsStr) -> Hresult {
        let w = wz(name);
        // SAFETY: RenameItem (slot 12): the item, a NUL-terminated name, no sink.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const u16, Obj) -> Hresult>(self.0.0, 12)(self.0.0, item.item.0, w.as_ptr(), null_mut()) }
    }

    /// `item` copied into the folder `to` (under `name`, or its own), queued.
    pub fn copy_item(&self, item: &ShellItem, to: &ShellItem, name: Option<&OsStr>) -> Hresult {
        let w = name.map(wz);
        // SAFETY: CopyItem (slot 16): the item, the folder, a NUL-terminated name or none, no sink.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, Obj, *const u16, Obj) -> Hresult>(self.0.0, 16)(self.0.0, item.item.0, to.item.0, w.as_ref().map_or(null(), |w| w.as_ptr()), null_mut()) }
    }

    /// `item` moved into the folder `to` (under `name`, or its own), queued.
    pub fn move_item(&self, item: &ShellItem, to: &ShellItem, name: Option<&OsStr>) -> Hresult {
        let w = name.map(wz);
        // SAFETY: MoveItem (slot 14), as copy_item.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, Obj, *const u16, Obj) -> Hresult>(self.0.0, 14)(self.0.0, item.item.0, to.item.0, w.as_ref().map_or(null(), |w| w.as_ptr()), null_mut()) }
    }

    /// `item` deleted (to the Recycle Bin with FOF_ALLOWUNDO), queued.
    pub fn delete_item(&self, item: &ShellItem) -> Hresult {
        // SAFETY: DeleteItem (slot 18): the item, no sink.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, Obj) -> Hresult>(self.0.0, 18)(self.0.0, item.item.0, null_mut()) }
    }

    /// What was queued, done: PerformOperations' answer, and whether any operation was
    /// aborted (each asked whatever the other says).
    pub fn perform_raw(&self) -> (Hresult, bool) {
        // SAFETY: PerformOperations (slot 21), GetAnyOperationsAborted (slot 22).
        unsafe {
            let hr = slot::<unsafe extern "system" fn(Obj) -> Hresult>(self.0.0, 21)(self.0.0);
            let mut aborted = 0i32;
            slot::<unsafe extern "system" fn(Obj, *mut i32) -> Hresult>(self.0.0, 22)(self.0.0, &mut aborted);
            (hr, aborted != 0)
        }
    }

    /// `f` run (it performs what was queued) with `events` told what the engine does: the item
    /// it is at, what it made where, how far it got. The sink lets go of `events` before this
    /// returns (a call after that finds nothing and goes on).
    pub fn with_events<R>(&self, events: &mut dyn FileOpEvents, f: impl FnOnce() -> R) -> R {
        // the caller's events, for the length of this call (lifetime cut: cleared below)
        // SAFETY: a fat pointer whose lifetime is erased; it is only read through while `events`
        // is borrowed by this call, and cleared from the sink before the call ends.
        let raw: *mut (dyn FileOpEvents + 'static) = unsafe { core::mem::transmute::<*mut dyn FileOpEvents, *mut (dyn FileOpEvents + 'static)>(events as *mut dyn FileOpEvents) };
        let sink = Box::into_raw(Box::new(SinkObj { vtbl: &SINK_VTBL, refs: core::sync::atomic::AtomicU32::new(1), events: core::cell::Cell::new(Some(raw)) }));
        let mut cookie = 0u32;
        // SAFETY: Advise (slot 3) with our sink, which it counts.
        let advised = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *mut u32) -> Hresult>(self.0.0, 3)(self.0.0, sink as Obj, &mut cookie) } >= 0;
        let r = f();
        // SAFETY: our sink (alive: we hold a count); Unadvise (slot 4) gives the engine's back;
        // ours released last.
        unsafe {
            (*sink).events.set(None);
            if advised {
                slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(self.0.0, 4)(self.0.0, cookie);
            }
            sink_release(sink);
        }
        r
    }

    /// What was queued, done (modal to the owner while it asks). Ok(true) when nothing was
    /// aborted.
    pub fn perform(&self) -> Result<bool, Hresult> {
        // SAFETY: PerformOperations (slot 21), GetAnyOperationsAborted (slot 22).
        unsafe {
            let hr = slot::<unsafe extern "system" fn(Obj) -> Hresult>(self.0.0, 21)(self.0.0);
            if hr < 0 {
                return Err(hr);
            }
            let mut aborted = 0i32;
            slot::<unsafe extern "system" fn(Obj, *mut i32) -> Hresult>(self.0.0, 22)(self.0.0, &mut aborted);
            Ok(aborted == 0)
        }
    }
}

/// Every Recycle Bin emptied, asking nothing (SHERB_NOCONFIRMATION). An empty bin answers
/// E_UNEXPECTED.
pub fn empty_recycle_bin(owner: Hwnd) -> Hresult {
    // SAFETY: a plain call; no root (every drive's bin).
    unsafe { SHEmptyRecycleBinW(owner.0 as *mut c_void, null(), 1) }
}

/// The window in front when it is this process's own (to own the shell's dialogs).
pub fn own_foreground_window() -> Hwnd {
    let w = crate::win::foreground();
    if !w.is_null() && crate::win::window_process(w) == crate::win::current_process_id() { Hwnd(w.0) } else { Hwnd(0) }
}

/// What the engine reports through FileOperation::with_events. A `false` answer cancels.
pub trait FileOpEvents {
    /// Before an item is renamed, moved, copied, deleted or made: the item and the name it
    /// goes by (when the call has one).
    fn pre(&mut self, item: Option<&ShellItem>, name: Option<&OsStr>) -> bool;
    /// After an item was moved, copied or deleted: the item, the result, and what it made
    /// (the copy, the item where it went, the item in the Recycle Bin; None when the delete was
    /// for good or nothing was made).
    fn post(&mut self, kind: PostKind, item: Option<&ShellItem>, hr: Hresult, made: Option<&ShellItem>) -> bool;
    /// After a rename or a new item: its result.
    fn done(&mut self, hr: Hresult) -> bool;
    /// How far the whole is.
    fn progress(&mut self, total: u32, done: u32) -> bool;
}

/// Which post a FileOpEvents::post is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostKind {
    Move,
    Copy,
    Delete,
}

/// HRESULT_FROM_WIN32(ERROR_CANCELLED).
pub const E_CANCELLED: Hresult = 0x8007_04C7_u32 as i32;
const IID_UNKNOWN: Guid = Guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_PROGRESS_SINK: Guid = Guid(0x04b0_f1a7, 0x9490, 0x44bc, [0x96, 0xe1, 0x42, 0x96, 0xa3, 0x12, 0x52, 0xe2]);

type Sk = *mut SinkObj;

#[repr(C)]
struct SinkVtbl {
    qi: unsafe extern "system" fn(Sk, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(Sk) -> u32,
    release: unsafe extern "system" fn(Sk) -> u32,
    start: unsafe extern "system" fn(Sk) -> Hresult,
    finish: unsafe extern "system" fn(Sk, Hresult) -> Hresult,
    pre_rename: unsafe extern "system" fn(Sk, u32, Obj, *const u16) -> Hresult,
    post_rename: unsafe extern "system" fn(Sk, u32, Obj, *const u16, Hresult, Obj) -> Hresult,
    pre_move: unsafe extern "system" fn(Sk, u32, Obj, Obj, *const u16) -> Hresult,
    post_move: unsafe extern "system" fn(Sk, u32, Obj, Obj, *const u16, Hresult, Obj) -> Hresult,
    pre_copy: unsafe extern "system" fn(Sk, u32, Obj, Obj, *const u16) -> Hresult,
    post_copy: unsafe extern "system" fn(Sk, u32, Obj, Obj, *const u16, Hresult, Obj) -> Hresult,
    pre_delete: unsafe extern "system" fn(Sk, u32, Obj) -> Hresult,
    post_delete: unsafe extern "system" fn(Sk, u32, Obj, Hresult, Obj) -> Hresult,
    pre_new: unsafe extern "system" fn(Sk, u32, Obj, *const u16) -> Hresult,
    post_new: unsafe extern "system" fn(Sk, u32, Obj, *const u16, *const u16, u32, Hresult, Obj) -> Hresult,
    update: unsafe extern "system" fn(Sk, u32, u32) -> Hresult,
    reset_timer: unsafe extern "system" fn(Sk) -> Hresult,
    pause_timer: unsafe extern "system" fn(Sk) -> Hresult,
    resume_timer: unsafe extern "system" fn(Sk) -> Hresult,
}

#[repr(C)]
struct SinkObj {
    vtbl: *const SinkVtbl,
    refs: core::sync::atomic::AtomicU32,
    /// the caller's events while with_events runs; None after
    events: core::cell::Cell<Option<*mut (dyn FileOpEvents + 'static)>>,
}

static SINK_VTBL: SinkVtbl = SinkVtbl { qi: sink_qi, add_ref: sink_add_ref, release: sink_release, start: sink_ok, finish: sink_finish, pre_rename: sink_pre_rename, post_rename: sink_post_rename, pre_move: sink_pre_move, post_move: sink_post_move, pre_copy: sink_pre_move, post_copy: sink_post_copy, pre_delete: sink_pre_delete, post_delete: sink_post_delete, pre_new: sink_pre_rename, post_new: sink_post_new, update: sink_update, reset_timer: sink_ok, pause_timer: sink_ok, resume_timer: sink_ok };

unsafe extern "system" fn sink_qi(this: Sk, iid: *const Guid, out: *mut Obj) -> Hresult {
    const E_NOINTERFACE: Hresult = 0x8000_4002_u32 as i32;
    if out.is_null() || iid.is_null() {
        return E_NOINTERFACE;
    }
    // SAFETY: a live SinkObj; the caller's IID and out pointer.
    unsafe {
        if *iid == IID_UNKNOWN || *iid == IID_PROGRESS_SINK {
            (*this).refs.fetch_add(1, core::sync::atomic::Ordering::AcqRel);
            *out = this as Obj;
            return 0;
        }
        *out = null_mut();
    }
    E_NOINTERFACE
}

unsafe extern "system" fn sink_add_ref(this: Sk) -> u32 {
    // SAFETY: a live SinkObj.
    unsafe { (*this).refs.fetch_add(1, core::sync::atomic::Ordering::AcqRel) + 1 }
}

unsafe extern "system" fn sink_release(this: Sk) -> u32 {
    // SAFETY: a live SinkObj; at 0 back into its Box, once.
    unsafe {
        let r = (*this).refs.fetch_sub(1, core::sync::atomic::Ordering::AcqRel) - 1;
        if r == 0 {
            drop(Box::from_raw(this));
        }
        r
    }
}

/// The caller's events, when with_events is still running: their answer as an HRESULT.
fn tell(this: Sk, f: impl FnOnce(&mut dyn FileOpEvents) -> bool) -> Hresult {
    // SAFETY: a live SinkObj; the events pointer is only set while with_events borrows them,
    // on this thread (the engine calls its sink on the thread performing).
    let ev = unsafe { (*this).events.get() };
    match ev {
        Some(e) => {
            // SAFETY: as above.
            let events = unsafe { &mut *e };
            if f(events) {
                0
            } else {
                E_CANCELLED
            }
        }
        None => 0,
    }
}

fn name_of(p: *const u16) -> Option<OsString> {
    if p.is_null() {
        return None;
    }
    // SAFETY: a NUL-terminated string the engine hands over for the call.
    unsafe {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        (n > 0).then(|| OsString::from_wide(core::slice::from_raw_parts(p, n)))
    }
}

unsafe extern "system" fn sink_ok(_: Sk) -> Hresult {
    0
}
unsafe extern "system" fn sink_finish(_: Sk, _: Hresult) -> Hresult {
    0
}
unsafe extern "system" fn sink_pre_rename(this: Sk, _: u32, item: Obj, name: *const u16) -> Hresult {
    tell(this, |e| e.pre(ShellItem::lent(item).as_ref(), name_of(name).as_deref()))
}
unsafe extern "system" fn sink_post_rename(this: Sk, _: u32, _: Obj, _: *const u16, hr: Hresult, _: Obj) -> Hresult {
    tell(this, |e| e.done(hr))
}
unsafe extern "system" fn sink_pre_move(this: Sk, _: u32, item: Obj, _: Obj, name: *const u16) -> Hresult {
    tell(this, |e| e.pre(ShellItem::lent(item).as_ref(), name_of(name).as_deref()))
}
unsafe extern "system" fn sink_post_move(this: Sk, _: u32, item: Obj, _: Obj, _: *const u16, hr: Hresult, made: Obj) -> Hresult {
    tell(this, |e| e.post(PostKind::Move, ShellItem::lent(item).as_ref(), hr, ShellItem::lent(made).as_ref()))
}
unsafe extern "system" fn sink_post_copy(this: Sk, _: u32, item: Obj, _: Obj, _: *const u16, hr: Hresult, made: Obj) -> Hresult {
    tell(this, |e| e.post(PostKind::Copy, ShellItem::lent(item).as_ref(), hr, ShellItem::lent(made).as_ref()))
}
unsafe extern "system" fn sink_pre_delete(this: Sk, _: u32, item: Obj) -> Hresult {
    tell(this, |e| e.pre(ShellItem::lent(item).as_ref(), None))
}
unsafe extern "system" fn sink_post_delete(this: Sk, _: u32, item: Obj, hr: Hresult, made: Obj) -> Hresult {
    tell(this, |e| e.post(PostKind::Delete, ShellItem::lent(item).as_ref(), hr, ShellItem::lent(made).as_ref()))
}
unsafe extern "system" fn sink_post_new(this: Sk, _: u32, _: Obj, _: *const u16, _: *const u16, _: u32, hr: Hresult, _: Obj) -> Hresult {
    tell(this, |e| e.done(hr))
}
unsafe extern "system" fn sink_update(this: Sk, total: u32, done: u32) -> Hresult {
    tell(this, |e| e.progress(total, done))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_pc_and_a_folder() {
        let _sta = crate::com::Apartment::new();
        let pc = ShellItem::from_parsing(OsStr::new("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}")).unwrap();
        assert!(pc.display_name(SIGDN_NORMAL).is_some_and(|n| !n.is_empty()));
        let drives: Vec<OsString> = pc.children().unwrap().filter_map(|c| c.display_name(SIGDN_PARSING)).collect();
        let sys = std::env::var("SystemDrive").unwrap_or("C:".into());
        assert!(drives.iter().any(|d| d.to_string_lossy().eq_ignore_ascii_case(&format!("{sys}\\"))), "{drives:?}");
        // a folder's items, with their properties
        let dir = std::env::temp_dir().join(format!("rdil-shellitem-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello").unwrap();
        let f = ShellItem::from_parsing(dir.as_os_str()).unwrap();
        let kids: Vec<ShellItem> = f.children().unwrap().collect();
        assert_eq!(kids.len(), 1);
        assert_eq!(kids[0].u64(&KEY_SIZE), Some(5));
        assert!(kids[0].filetime(&KEY_MODIFIED).is_some_and(|t| t > 0));
        assert_eq!(kids[0].attributes(SFGAO_FOLDER), 0);
        assert!(kids[0].parent().and_then(|p| p.display_name(SIGDN_PARSING)).is_some_and(|p| p == dir.as_os_str()));
        assert!(prop_key_by_name("System.Recycle.DeletedFrom").is_some());
        assert!(ShellItems::of(&[&kids[0]]).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    struct Seen {
        pre: usize,
        posts: Vec<(PostKind, OsString, Option<OsString>)>,
    }

    impl FileOpEvents for Seen {
        fn pre(&mut self, _: Option<&ShellItem>, _: Option<&OsStr>) -> bool {
            self.pre += 1;
            true
        }
        fn post(&mut self, kind: PostKind, item: Option<&ShellItem>, hr: Hresult, made: Option<&ShellItem>) -> bool {
            assert!(hr >= 0);
            self.posts.push((kind, item.and_then(|i| i.display_name(SIGDN_FILESYSPATH)).unwrap_or_default(), made.and_then(|m| m.display_name(SIGDN_FILESYSPATH))));
            true
        }
        fn done(&mut self, _: Hresult) -> bool {
            true
        }
        fn progress(&mut self, _: u32, _: u32) -> bool {
            true
        }
    }

    #[test]
    fn the_engine_tells_what_it_made() {
        let _sta = crate::com::Apartment::new();
        let dir = std::env::temp_dir().join(format!("rdil-fileop-{}", std::process::id()));
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("x.txt"), "x").unwrap();
        let op = FileOperation::new(FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI, Hwnd(0)).unwrap();
        let x = ShellItem::from_parsing(a.join("x.txt").as_os_str()).unwrap();
        let to = ShellItem::from_parsing(b.as_os_str()).unwrap();
        assert!(op.copy_item(&x, &to, Some(OsStr::new("y.txt"))) >= 0);
        let mut seen = Seen { pre: 0, posts: Vec::new() };
        let (hr, aborted) = op.with_events(&mut seen, || op.perform_raw());
        assert!(hr >= 0 && !aborted);
        assert!(seen.pre >= 1);
        assert_eq!(seen.posts, [(PostKind::Copy, a.join("x.txt").into_os_string(), Some(b.join("y.txt").into_os_string()))]);
        // an item by its ID list, and a delete for good (no FOF_ALLOWUNDO): nothing made
        let y = ShellItem::from_parsing(b.join("y.txt").as_os_str()).unwrap();
        let again = ShellItem::from_id_list(&y.id_list()).unwrap();
        assert_eq!(again.display_name(SIGDN_FILESYSPATH), y.display_name(SIGDN_FILESYSPATH));
        let op = FileOperation::new(FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI, Hwnd(0)).unwrap();
        assert!(op.delete_item(&again) >= 0);
        let mut seen = Seen { pre: 0, posts: Vec::new() };
        op.with_events(&mut seen, || op.perform_raw());
        assert_eq!(seen.posts.len(), 1);
        assert!(!b.join("y.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
