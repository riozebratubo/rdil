//! Drag and drop the shell's way (D95, an app's dnd.cpp): a drag's data object held past one
//! call, the shell's own drop target for a path (a folder, a drive, a place, a .zip or a
//! program) with the calls forwarded to it, the drag image helper that draws the drag's
//! picture over a window, and the shell's data object for items handed to SHDoDragDrop.
//!
//! Only clients of system objects: no COM server of ours here (the drop target the window
//! registers is dragdrop's, over the app's handler).

use crate::com::{Com, Guid, Hresult, Obj, slot};
use crate::dataobj::{DataObject, FormatEtc, StgMedium};
use crate::dragdrop::DataView;
use crate::win::{Hwnd, Point};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHParseDisplayName(name: *const u16, bc: Obj, out: *mut *mut c_void, want: u32, got: *mut u32) -> Hresult;
    fn SHBindToParent(id: *const c_void, iid: *const Guid, out: *mut Obj, last: *mut *const c_void) -> Hresult;
    fn SHBindToObject(parent: Obj, id: *const c_void, bc: Obj, iid: *const Guid, out: *mut Obj) -> Hresult;
    fn SHCreateShellItemArray(parent: *const c_void, sf: Obj, n: u32, kids: *const *mut c_void, out: *mut Obj) -> Hresult;
    fn SHCreateShellItemArrayFromIDLists(n: u32, ids: *const *mut c_void, out: *mut Obj) -> Hresult;
    fn SHDoDragDrop(h: *mut c_void, data: Obj, source: Obj, ok: u32, effect: *mut u32) -> Hresult;
    fn DragQueryFileW(h: *mut c_void, i: u32, buf: *mut u16, n: u32) -> u32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(p: *mut c_void);
    fn ReleaseStgMedium(m: *mut StgMedium);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, n: usize) -> *mut c_void;
    fn GlobalLock(h: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(h: *mut c_void) -> i32;
    fn GlobalFree(h: *mut c_void) -> *mut c_void;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAsyncKeyState(vk: i32) -> i16;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
}

const IID_SHELL_FOLDER: Guid = Guid(0x0002_14E6, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_DROP_TARGET: Guid = Guid(0x0000_0122, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_DATA_OBJECT: Guid = Guid(0x0000_010E, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const CLSID_DRAG_DROP_HELPER: Guid = Guid(0x4657_278A, 0x411B, 0x11D2, [0x83, 0x9A, 0x00, 0xC0, 0x4F, 0xD9, 0x18, 0xD0]);
const IID_DROP_TARGET_HELPER: Guid = Guid(0x4657_278B, 0x411B, 0x11D2, [0x83, 0x9A, 0x00, 0xC0, 0x4F, 0xD9, 0x18, 0xD0]);
const BHID_DATA_OBJECT: Guid = Guid(0xB8C0_BD9F, 0xED24, 0x455C, [0x83, 0xE6, 0xD5, 0x39, 0x0C, 0x4F, 0xE8, 0xC4]);
const CF_HDROP: u16 = 15;
const TYMED_HGLOBAL: u32 = 1;
const DVASPECT_CONTENT: u32 = 1;
const GHND: u32 = 0x0042;

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// An ID list the shell made (CoTaskMem), freed when it goes.
struct IdList(*mut c_void);

impl IdList {
    fn parse(path: &OsStr) -> Option<IdList> {
        if path.is_empty() {
            return None;
        }
        let w = wide(path);
        let mut id = null_mut();
        // SAFETY: a NUL-terminated name; the ID list is ours (freed on drop).
        (unsafe { SHParseDisplayName(w.as_ptr(), null_mut(), &mut id, 0, null_mut()) } >= 0 && !id.is_null()).then_some(IdList(id))
    }
}

impl Drop for IdList {
    fn drop(&mut self) {
        // SAFETY: freed once, CoTaskMem the shell allocated.
        unsafe { CoTaskMemFree(self.0) };
    }
}

// ---- the incoming drag's data, held ----

/// A drag's data object held past the call that lent it (DragEnter to Drop).
pub struct HeldData(Com);

impl HeldData {
    /// The data object `view` lends, one count taken. None for none.
    pub fn of(view: &DataView) -> Option<HeldData> {
        // SAFETY: the object the system lent for this call is live; a count of our own.
        unsafe { Com::borrowed(view.obj()) }.map(HeldData)
    }

    pub fn view(&self) -> DataView {
        DataView::of(self.0.0)
    }
}

impl DataView {
    /// Whether it offers format `cf` in an HGLOBAL.
    pub fn has(&self, cf: u16) -> bool {
        self.query_get(cf)
    }

    /// Explorer's files (CF_HDROP) as they are named, not made lossy.
    pub fn paths(&self) -> Vec<OsString> {
        let mut out = Vec::new();
        let obj = self.obj();
        if obj.is_null() {
            return out;
        }
        let mut f = FormatEtc { cf: CF_HDROP, ptd: null_mut(), aspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL };
        let mut m = StgMedium { tymed: 0, hglobal: null_mut(), unk_for_release: null_mut() };
        // SAFETY: IDataObject::GetData (slot 3); DragQueryFileW on the locked HDROP, each
        // name sized first; the medium released after.
        unsafe {
            if slot::<unsafe extern "system" fn(Obj, *mut FormatEtc, *mut StgMedium) -> Hresult>(obj, 3)(obj, &mut f, &mut m) != 0 {
                return out;
            }
            let h = GlobalLock(m.hglobal);
            if !h.is_null() {
                let n = DragQueryFileW(h, 0xFFFF_FFFF, null_mut(), 0);
                for i in 0..n {
                    let len = DragQueryFileW(h, i, null_mut(), 0);
                    let mut w = vec![0u16; len as usize + 1];
                    DragQueryFileW(h, i, w.as_mut_ptr(), len + 1);
                    out.push(OsString::from_wide(&w[..len as usize]));
                }
                GlobalUnlock(m.hglobal);
            }
            ReleaseStgMedium(&mut m);
        }
        out
    }

    /// A DWORD set on it under the registered format `name` ("Performed DropEffect"): what a
    /// drop did, told to the drag's source.
    pub fn set_dword(&self, name: &str, value: u32) {
        let obj = self.obj();
        if obj.is_null() {
            return;
        }
        let n: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a DWORD-sized HGLOBAL of ours, written while locked; SetData (slot 7) with
        // fRelease takes it, freed here only when refused.
        unsafe {
            let h = GlobalAlloc(GHND, 4);
            if h.is_null() {
                return;
            }
            let p = GlobalLock(h) as *mut u32;
            if p.is_null() {
                GlobalFree(h);
                return;
            }
            p.write_unaligned(value);
            GlobalUnlock(h);
            let mut f = FormatEtc { cf: RegisterClipboardFormatW(n.as_ptr()) as u16, ptd: null_mut(), aspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL };
            let mut m = StgMedium { tymed: TYMED_HGLOBAL, hglobal: h, unk_for_release: null_mut() };
            if slot::<unsafe extern "system" fn(Obj, *mut FormatEtc, *mut StgMedium, i32) -> Hresult>(obj, 7)(obj, &mut f, &mut m, 1) < 0 {
                GlobalFree(h);
            }
        }
    }
}

// ---- the shell's drop target for a path ----

type Enter = unsafe extern "system" fn(Obj, Obj, u32, Point, *mut u32) -> Hresult;
type Over = unsafe extern "system" fn(Obj, u32, Point, *mut u32) -> Hresult;
type Plain = unsafe extern "system" fn(Obj) -> Hresult;

/// The shell's IDropTarget of one place: what Explorer does with a drop there (copies,
/// moves, links, the right button's menu, a .zip or a program taking files, conflicts).
pub struct ShellTarget(Com);

impl ShellTarget {
    /// The target of `path` -- a folder, a drive, a place the shell shows, a file that takes
    /// drops -- owned by window `h`. None when it has none.
    pub fn for_path(path: &OsStr, h: Hwnd) -> Option<ShellTarget> {
        let id = IdList::parse(path)?;
        let (mut parent, mut child) = (null_mut(), core::ptr::null());
        // SAFETY: the ID list is ours; SHBindToParent gives the parent folder (ours) and the
        // child's part inside `id` (alive while `id` is).
        let sf = Com::made(unsafe { SHBindToParent(id.0, &IID_SHELL_FOLDER, &mut parent, &mut child) }, parent).ok()?;
        let mut t = null_mut();
        // SAFETY: IShellFolder::GetUIObjectOf (slot 10): one child, IDropTarget asked.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void, u32, *const *const c_void, *const Guid, *mut u32, *mut Obj) -> Hresult>(sf.0, 10)(sf.0, h.0 as *mut c_void, 1, &child, &IID_DROP_TARGET, null_mut(), &mut t) };
        drop(id);
        Com::made(hr, t).ok().map(ShellTarget)
    }

    /// DragEnter: the effect it would take, or None when it refuses the drag.
    pub fn enter(&self, data: &DataView, keys: u32, pt: Point, allowed: u32) -> Option<u32> {
        let mut e = allowed;
        // SAFETY: IDropTarget::DragEnter (slot 3) with the drag's live data object.
        (unsafe { slot::<Enter>(self.0.0, 3)(self.0.0, data.obj(), keys, pt, &mut e) } >= 0).then_some(e)
    }

    pub fn over(&self, keys: u32, pt: Point, allowed: u32) -> u32 {
        let mut e = allowed;
        // SAFETY: IDropTarget::DragOver (slot 4).
        unsafe { slot::<Over>(self.0.0, 4)(self.0.0, keys, pt, &mut e) };
        e
    }

    pub fn leave(&self) {
        // SAFETY: IDropTarget::DragLeave (slot 5).
        unsafe { slot::<Plain>(self.0.0, 5)(self.0.0) };
    }

    /// Drop: the shell does it; the effect it took.
    pub fn drop_on(&self, data: &DataView, keys: u32, pt: Point, offered: u32) -> u32 {
        let mut e = offered;
        // SAFETY: IDropTarget::Drop (slot 6) with the drag's live data object.
        unsafe { slot::<Enter>(self.0.0, 6)(self.0.0, data.obj(), keys, pt, &mut e) };
        e
    }
}

// ---- the drag's picture over a window ----

/// The shell's drag image helper (IDropTargetHelper): draws the drag's picture, and what a
/// drop would do, over a window of ours.
pub struct DropHelper(Com);

impl DropHelper {
    pub fn new() -> Option<DropHelper> {
        Com::create(&CLSID_DRAG_DROP_HELPER, &IID_DROP_TARGET_HELPER, true).ok().map(DropHelper)
    }

    pub fn enter(&self, h: Hwnd, data: &DataView, pt: Point, effect: u32) {
        let mut p = pt;
        // SAFETY: IDropTargetHelper::DragEnter (slot 3): our window, the live data object.
        unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void, Obj, *mut Point, u32) -> Hresult>(self.0.0, 3)(self.0.0, h.0 as *mut c_void, data.obj(), &mut p, effect) };
    }

    pub fn leave(&self) {
        // SAFETY: IDropTargetHelper::DragLeave (slot 4).
        unsafe { slot::<Plain>(self.0.0, 4)(self.0.0) };
    }

    pub fn over(&self, pt: Point, effect: u32) {
        let mut p = pt;
        // SAFETY: IDropTargetHelper::DragOver (slot 5).
        unsafe { slot::<unsafe extern "system" fn(Obj, *mut Point, u32) -> Hresult>(self.0.0, 5)(self.0.0, &mut p, effect) };
    }

    pub fn drop_on(&self, data: &DataView, pt: Point, effect: u32) {
        let mut p = pt;
        // SAFETY: IDropTargetHelper::Drop (slot 6) with the live data object.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *mut Point, u32) -> Hresult>(self.0.0, 6)(self.0.0, data.obj(), &mut p, effect) };
    }
}

// ---- a drag out ----

/// Why the shell's data object for items could not be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragDataError {
    /// the folder could not be parsed: the items are to be taken by their whole paths
    Folder,
    /// so many of the items the shell no longer finds (no drag without them)
    Missing(usize),
    Failed,
}

/// The data object a drag out carries: the shell's own for items (what Explorer offers), or
/// one of ours.
pub struct DragData(Com);

impl From<DataObject> for DragData {
    fn from(d: DataObject) -> DragData {
        DragData(d.0)
    }
}

fn data_of_array(hr: Hresult, items: Obj) -> Result<DragData, DragDataError> {
    let items = Com::made(hr, items).map_err(|_| DragDataError::Failed)?;
    let mut d = null_mut();
    // SAFETY: IShellItemArray::BindToHandler (slot 3) for its data object.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const Guid, *const Guid, *mut Obj) -> Hresult>(items.0, 3)(items.0, null_mut(), &BHID_DATA_OBJECT, &IID_DATA_OBJECT, &mut d) };
    Com::made(hr, d).map(DragData).map_err(|_| DragDataError::Failed)
}

impl DragData {
    /// Items `names` of `folder`: the folder parsed once, each item by its name in it (not
    /// every item's whole path from the desktop down).
    pub fn of_names_in(folder: &OsStr, names: &[OsString]) -> Result<DragData, DragDataError> {
        let parent = IdList::parse(folder).ok_or(DragDataError::Folder)?;
        let mut s = null_mut();
        // SAFETY: the folder's ID list is ours; its IShellFolder is ours.
        let sf = Com::made(unsafe { SHBindToObject(null_mut(), parent.0, null_mut(), &IID_SHELL_FOLDER, &mut s) }, s).map_err(|_| DragDataError::Folder)?;
        let mut kids: Vec<IdList> = Vec::with_capacity(names.len());
        let mut gone = 0;
        for name in names {
            let mut w = wide(name);
            let mut kid = null_mut();
            // SAFETY: IShellFolder::ParseDisplayName (slot 3) of a NUL-terminated name; the
            // relative ID list is ours (freed by IdList).
            let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void, Obj, *mut u16, *mut u32, *mut *mut c_void, *mut u32) -> Hresult>(sf.0, 3)(sf.0, null_mut(), null_mut(), w.as_mut_ptr(), null_mut(), &mut kid, null_mut()) };
            let kid = (!kid.is_null()).then_some(IdList(kid));
            match kid {
                // a child: one item, the next one's size 0 (ILIsChild)
                // SAFETY: an ID list is a run of items, each led by its u16 size, ended by 0.
                Some(k) if hr >= 0 && unsafe { is_child(k.0) } => kids.push(k),
                _ => gone += 1,
            }
        }
        if gone > 0 {
            return Err(DragDataError::Missing(gone));
        }
        if kids.is_empty() {
            return Err(DragDataError::Failed);
        }
        let ids: Vec<*mut c_void> = kids.iter().map(|k| k.0).collect();
        let mut items = null_mut();
        // SAFETY: the parent's ID list, its folder and the children, as many as said.
        let hr = unsafe { SHCreateShellItemArray(parent.0, sf.0, ids.len() as u32, ids.as_ptr(), &mut items) };
        data_of_array(hr, items)
    }

    /// Items by their whole paths.
    pub fn of_paths(paths: &[OsString]) -> Result<DragData, DragDataError> {
        let ids: Vec<IdList> = paths.iter().filter_map(|p| IdList::parse(p)).collect();
        if ids.len() < paths.len() {
            return Err(DragDataError::Missing(paths.len() - ids.len()));
        }
        let raw: Vec<*mut c_void> = ids.iter().map(|k| k.0).collect();
        let mut items = null_mut();
        // SAFETY: the ID lists, as many as said.
        let hr = unsafe { SHCreateShellItemArrayFromIDLists(raw.len() as u32, raw.as_ptr(), &mut items) };
        data_of_array(hr, items)
    }

    /// SHDoDragDrop with the shell's own drop source (it knows both buttons and Escape, and
    /// draws the items' picture), owned by `h`: modal until the drag ends. The effect.
    pub fn shell_drag(&self, h: Hwnd, allowed: u32) -> u32 {
        let mut effect = 0;
        // SAFETY: our data object's reference is held for the call; a null source is the
        // shell's own.
        unsafe { SHDoDragDrop(h.0 as *mut c_void, self.0.0, null_mut(), allowed, &mut effect) };
        effect
    }
}

/// # Safety
/// `id` is a valid ID list.
unsafe fn is_child(id: *const c_void) -> bool {
    // SAFETY: the caller vouches for the list; its first size and the one after it.
    unsafe {
        let p = id as *const u8;
        let n = (p as *const u16).read_unaligned() as usize;
        n != 0 && (p.add(n) as *const u16).read_unaligned() == 0
    }
}

/// The left or the right button held now (a flick shorter than a frame let go already).
pub fn left_or_right_held() -> bool {
    // SAFETY: plain queries.
    unsafe { ((GetAsyncKeyState(0x01) as u16 | GetAsyncKeyState(0x02) as u16) & 0x8000) != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_s_items_and_targets() {
        let _a = crate::com::Apartment::new();
        let dir = std::env::temp_dir().join(format!("rdil-shelldrop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"a").unwrap();
        std::fs::write(dir.join("b.txt"), b"b").unwrap();
        let names = [OsString::from("a.txt"), OsString::from("b.txt")];
        assert!(DragData::of_names_in(dir.as_os_str(), &names).is_ok());
        assert_eq!(DragData::of_names_in(dir.as_os_str(), &[OsString::from("a.txt"), OsString::from("gone.txt")]).err(), Some(DragDataError::Missing(1)));
        assert!(DragData::of_paths(&[dir.join("a.txt").into_os_string()]).is_ok());
        assert!(ShellTarget::for_path(dir.as_os_str(), Hwnd::NULL).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
