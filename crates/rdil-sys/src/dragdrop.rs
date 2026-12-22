//! OLE drag and drop (DIL's dil_drop_win32.cpp): a drop target on a window, whose calls go
//! to a safe [`DropHandler`]; reading what a drag carries; and a drag out of the app
//! ([`do_drag_drop`]: a data object of bytes by format and a drop source).
//!
//! The three COM servers are hand vtables (DECISIONS D68, UNSAFE_LEDGER #8): a `Box` whose
//! first field is the vtable pointer, reached by the system through that pointer, counted
//! with AddRef/Release, and freed when the count reaches 0. `this` is only ever turned back
//! into the box it came from.

use crate::com::{Guid, Hresult};
use crate::win::{Hwnd, Point};
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering};

type Obj = *mut c_void;

const S_OK: Hresult = 0;
const E_NOINTERFACE: Hresult = 0x8000_4002_u32 as i32;
const E_NOTIMPL: Hresult = 0x8000_4001_u32 as i32;
const E_OUTOFMEMORY: Hresult = 0x8007_000E_u32 as i32;
const DV_E_FORMATETC: Hresult = 0x8004_0064_u32 as i32;
const OLE_E_ADVISENOTSUPPORTED: Hresult = 0x8004_0003_u32 as i32;
const DRAGDROP_S_DROP: Hresult = 0x0004_0100;
const DRAGDROP_S_CANCEL: Hresult = 0x0004_0101;
const DRAGDROP_S_USEDEFAULTCURSORS: Hresult = 0x0004_0102;
pub const DROPEFFECT_NONE: u32 = 0;
pub const DROPEFFECT_COPY: u32 = 1;
pub const DROPEFFECT_MOVE: u32 = 2;
pub const DROPEFFECT_LINK: u32 = 4;
const TYMED_HGLOBAL: u32 = 1;
const DVASPECT_CONTENT: u32 = 1;
const DATADIR_GET: u32 = 1;
const GMEM_MOVEABLE: u32 = 0x0002;
pub const MK_LBUTTON: u32 = 0x0001;
pub const MK_RBUTTON: u32 = 0x0002;
pub const MK_SHIFT: u32 = 0x0004;
pub const MK_CONTROL: u32 = 0x0008;
pub const MK_MBUTTON: u32 = 0x0010;
pub const MK_ALT: u32 = 0x0020;
pub const CF_UNICODETEXT: u16 = 13;
pub const CF_HDROP: u16 = 15;

const IID_IUNKNOWN: Guid = Guid(0x0000_0000, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IDROPTARGET: Guid = Guid(0x0000_0122, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IDROPSOURCE: Guid = Guid(0x0000_0121, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IDATAOBJECT: Guid = Guid(0x0000_010E, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

use crate::dataobj::{FormatEtc, StgMedium};

#[link(name = "ole32")]
unsafe extern "system" {
    fn RegisterDragDrop(h: *mut c_void, target: Obj) -> Hresult;
    fn RevokeDragDrop(h: *mut c_void) -> Hresult;
    fn DoDragDrop(data: Obj, source: Obj, ok: u32, effect: *mut u32) -> Hresult;
    fn ReleaseStgMedium(m: *mut StgMedium);
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn DragQueryFileW(h: *mut c_void, i: u32, buf: *mut u16, n: u32) -> u32;
    fn SHCreateStdEnumFmtEtc(n: u32, fmts: *const FormatEtc, out: *mut Obj) -> Hresult;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, n: usize) -> *mut c_void;
    fn GlobalLock(h: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(h: *mut c_void) -> i32;
    fn GlobalSize(h: *mut c_void) -> usize;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAsyncKeyState(vk: i32) -> i16;
}

fn same(a: &Guid, b: *const Guid) -> bool {
    // SAFETY: the system hands a valid IID pointer to QueryInterface.
    !b.is_null() && unsafe { *b == *a }
}

// ---- reading what a drag carries ----

/// An incoming drag's data object, for the length of one call.
pub struct DataView {
    obj: Obj,
}

impl DataView {
    pub(crate) fn of(obj: Obj) -> DataView {
        DataView { obj }
    }

    pub(crate) fn obj(&self) -> Obj {
        self.obj
    }

    /// A format's bytes (an HGLOBAL), or None.
    pub fn bytes(&self, cf: u16) -> Option<Vec<u8>> {
        self.get(cf)
    }

    pub(crate) fn query_get(&self, cf: u16) -> bool {
        if self.obj.is_null() {
            return false;
        }
        let mut f = FormatEtc { cf, ptd: null_mut(), aspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL };
        // SAFETY: IDataObject::QueryGetData (slot 5) on the object the system lent.
        unsafe { crate::com::slot::<unsafe extern "system" fn(Obj, *mut FormatEtc) -> Hresult>(self.obj, 5)(self.obj, &mut f) == S_OK }
    }

    /// The format's bytes, or None.
    fn get(&self, cf: u16) -> Option<Vec<u8>> {
        if self.obj.is_null() {
            return None;
        }
        let mut f = FormatEtc { cf, ptd: null_mut(), aspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL };
        let mut m = StgMedium { tymed: 0, hglobal: null_mut(), unk_for_release: null_mut() };
        // SAFETY: IDataObject::GetData (slot 3); the medium is released after it is read
        // within its GlobalSize while locked.
        unsafe {
            if crate::com::slot::<unsafe extern "system" fn(Obj, *mut FormatEtc, *mut StgMedium) -> Hresult>(self.obj, 3)(self.obj, &mut f, &mut m) != S_OK {
                return None;
            }
            let mut out = None;
            if m.tymed == TYMED_HGLOBAL && !m.hglobal.is_null() {
                let n = GlobalSize(m.hglobal);
                let p = GlobalLock(m.hglobal) as *const u8;
                if !p.is_null() {
                    out = Some(core::slice::from_raw_parts(p, n).to_vec());
                    GlobalUnlock(m.hglobal);
                }
            }
            ReleaseStgMedium(&mut m);
            out
        }
    }

    pub fn offers_files(&self) -> bool {
        self.query_get(CF_HDROP)
    }

    pub fn offers_text(&self) -> bool {
        self.query_get(CF_UNICODETEXT)
    }

    /// Explorer's files (CF_HDROP).
    pub fn files(&self) -> Vec<String> {
        let mut f = FormatEtc { cf: CF_HDROP, ptd: null_mut(), aspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL };
        let mut m = StgMedium { tymed: 0, hglobal: null_mut(), unk_for_release: null_mut() };
        let mut out = Vec::new();
        if self.obj.is_null() {
            return out;
        }
        // SAFETY: IDataObject::GetData; DragQueryFileW on the locked HDROP, sized first;
        // the medium released after.
        unsafe {
            if crate::com::slot::<unsafe extern "system" fn(Obj, *mut FormatEtc, *mut StgMedium) -> Hresult>(self.obj, 3)(self.obj, &mut f, &mut m) != S_OK {
                return out;
            }
            let h = GlobalLock(m.hglobal);
            if !h.is_null() {
                let n = DragQueryFileW(h, 0xFFFF_FFFF, null_mut(), 0);
                for i in 0..n {
                    let len = DragQueryFileW(h, i, null_mut(), 0);
                    let mut w = vec![0u16; len as usize + 1];
                    DragQueryFileW(h, i, w.as_mut_ptr(), len + 1);
                    out.push(String::from_utf16_lossy(&w[..len as usize]));
                }
                GlobalUnlock(m.hglobal);
            }
            ReleaseStgMedium(&mut m);
        }
        out
    }

    /// Text (CF_UNICODETEXT), up to its NUL and never past the block.
    pub fn text(&self) -> String {
        let Some(b) = self.get(CF_UNICODETEXT) else { return String::new() };
        let w: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|&c| c != 0).collect();
        String::from_utf16_lossy(&w)
    }

    /// Whether this is the data object of our own drag that is out.
    pub fn is(&self, other: usize) -> bool {
        self.obj as usize == other
    }
}

// ---- the drop target ----

/// What a window's drop target does; the calls come on the window's thread, from its
/// message loop. `pt` is in screen pixels; `keys` MK_*; `allowed` and the answer DROPEFFECT_*.
pub trait DropHandler {
    fn enter(&mut self, data: &DataView, keys: u32, pt: Point, allowed: u32) -> u32;
    fn over(&mut self, keys: u32, pt: Point) -> u32;
    fn leave(&mut self);
    fn dropped(&mut self, data: &DataView, keys: u32, pt: Point) -> u32;
}

#[repr(C)]
struct TargetVtbl {
    qi: unsafe extern "system" fn(*mut TargetObj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut TargetObj) -> u32,
    release: unsafe extern "system" fn(*mut TargetObj) -> u32,
    drag_enter: unsafe extern "system" fn(*mut TargetObj, Obj, u32, Point, *mut u32) -> Hresult,
    drag_over: unsafe extern "system" fn(*mut TargetObj, u32, Point, *mut u32) -> Hresult,
    drag_leave: unsafe extern "system" fn(*mut TargetObj) -> Hresult,
    drop: unsafe extern "system" fn(*mut TargetObj, Obj, u32, Point, *mut u32) -> Hresult,
}

#[repr(C)]
struct TargetObj {
    vtbl: *const TargetVtbl,
    refs: AtomicU32,
    handler: Box<dyn DropHandler>,
}

static TARGET_VTBL: TargetVtbl = TargetVtbl { qi: t_qi, add_ref: t_add_ref, release: t_release, drag_enter: t_enter, drag_over: t_over, drag_leave: t_leave, drop: t_drop };

unsafe extern "system" fn t_qi(this: *mut TargetObj, iid: *const Guid, out: *mut Obj) -> Hresult {
    if same(&IID_IUNKNOWN, iid) || same(&IID_IDROPTARGET, iid) {
        // SAFETY: `this` is a live TargetObj (its count keeps it); `out` the system's.
        unsafe {
            (*this).refs.fetch_add(1, Ordering::AcqRel);
            *out = this as Obj;
        }
        return S_OK;
    }
    // SAFETY: as above.
    unsafe { *out = null_mut() };
    E_NOINTERFACE
}

unsafe extern "system" fn t_add_ref(this: *mut TargetObj) -> u32 {
    // SAFETY: a live TargetObj.
    unsafe { (*this).refs.fetch_add(1, Ordering::AcqRel) + 1 }
}

unsafe extern "system" fn t_release(this: *mut TargetObj) -> u32 {
    // SAFETY: a live TargetObj; at 0 it is turned back into the Box it came from, once.
    unsafe {
        let r = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if r == 0 {
            drop(Box::from_raw(this));
        }
        r
    }
}

unsafe extern "system" fn t_enter(this: *mut TargetObj, data: Obj, keys: u32, pt: Point, effect: *mut u32) -> Hresult {
    // SAFETY: a live TargetObj; `effect` the system's in/out word; `data` lent for the call.
    unsafe {
        let v = DataView { obj: data };
        *effect = (&mut *this).handler.enter(&v, keys, pt, *effect);
    }
    S_OK
}

unsafe extern "system" fn t_over(this: *mut TargetObj, keys: u32, pt: Point, effect: *mut u32) -> Hresult {
    // SAFETY: as t_enter.
    unsafe { *effect = (&mut *this).handler.over(keys, pt) };
    S_OK
}

unsafe extern "system" fn t_leave(this: *mut TargetObj) -> Hresult {
    // SAFETY: a live TargetObj.
    unsafe { (&mut *this).handler.leave() };
    S_OK
}

unsafe extern "system" fn t_drop(this: *mut TargetObj, data: Obj, keys: u32, pt: Point, effect: *mut u32) -> Hresult {
    // SAFETY: as t_enter.
    unsafe {
        let v = DataView { obj: data };
        *effect = (&mut *this).handler.dropped(&v, keys, pt);
    }
    S_OK
}

/// RegisterDragDrop with `handler` as the window's target (OleInitialize must have run on
/// this thread). False when refused.
pub fn register_target(h: Hwnd, handler: Box<dyn DropHandler>) -> bool {
    let obj = Box::into_raw(Box::new(TargetObj { vtbl: &TARGET_VTBL, refs: AtomicU32::new(1), handler }));
    // SAFETY: a TargetObj starting with its vtable pointer; the registration takes its own
    // reference, and ours is let go of after.
    unsafe {
        let hr = RegisterDragDrop(h.0 as *mut c_void, obj as Obj);
        t_release(obj);
        hr >= 0
    }
}

pub fn revoke_target(h: Hwnd) {
    // SAFETY: a plain call; the registration lets go of its reference.
    unsafe { RevokeDragDrop(h.0 as *mut c_void) };
}

// ---- a drag out ----

#[repr(C)]
struct DataVtbl {
    qi: unsafe extern "system" fn(*mut DataObj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut DataObj) -> u32,
    release: unsafe extern "system" fn(*mut DataObj) -> u32,
    get_data: unsafe extern "system" fn(*mut DataObj, *const FormatEtc, *mut StgMedium) -> Hresult,
    get_data_here: unsafe extern "system" fn(*mut DataObj, *const FormatEtc, *mut StgMedium) -> Hresult,
    query_get_data: unsafe extern "system" fn(*mut DataObj, *const FormatEtc) -> Hresult,
    get_canonical: unsafe extern "system" fn(*mut DataObj, *const FormatEtc, *mut FormatEtc) -> Hresult,
    set_data: unsafe extern "system" fn(*mut DataObj, *const FormatEtc, *mut StgMedium, i32) -> Hresult,
    enum_format: unsafe extern "system" fn(*mut DataObj, u32, *mut Obj) -> Hresult,
    d_advise: unsafe extern "system" fn(*mut DataObj, *const FormatEtc, u32, Obj, *mut u32) -> Hresult,
    d_unadvise: unsafe extern "system" fn(*mut DataObj, u32) -> Hresult,
    enum_d_advise: unsafe extern "system" fn(*mut DataObj, *mut Obj) -> Hresult,
}

#[repr(C)]
struct DataObj {
    vtbl: *const DataVtbl,
    refs: AtomicU32,
    entries: Vec<(u16, Vec<u8>)>,
}

static DATA_VTBL: DataVtbl = DataVtbl { qi: d_qi, add_ref: d_add_ref, release: d_release, get_data: d_get_data, get_data_here: d_not_impl2, query_get_data: d_query, get_canonical: d_canonical, set_data: d_set_data, enum_format: d_enum, d_advise, d_unadvise, enum_d_advise: d_enum_advise };

fn find(entries: &[(u16, Vec<u8>)], f: *const FormatEtc) -> Option<usize> {
    if f.is_null() {
        return None;
    }
    // SAFETY: the system's FORMATETC for the call.
    let f = unsafe { *f };
    if f.tymed & TYMED_HGLOBAL == 0 || f.aspect != DVASPECT_CONTENT {
        return None;
    }
    entries.iter().position(|e| e.0 == f.cf)
}

unsafe extern "system" fn d_qi(this: *mut DataObj, iid: *const Guid, out: *mut Obj) -> Hresult {
    if same(&IID_IUNKNOWN, iid) || same(&IID_IDATAOBJECT, iid) {
        // SAFETY: a live DataObj; `out` the system's.
        unsafe {
            (*this).refs.fetch_add(1, Ordering::AcqRel);
            *out = this as Obj;
        }
        return S_OK;
    }
    // SAFETY: as above.
    unsafe { *out = null_mut() };
    E_NOINTERFACE
}

unsafe extern "system" fn d_add_ref(this: *mut DataObj) -> u32 {
    // SAFETY: a live DataObj.
    unsafe { (*this).refs.fetch_add(1, Ordering::AcqRel) + 1 }
}

unsafe extern "system" fn d_release(this: *mut DataObj) -> u32 {
    // SAFETY: a live DataObj; at 0 back into its Box, once.
    unsafe {
        let r = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if r == 0 {
            drop(Box::from_raw(this));
        }
        r
    }
}

unsafe extern "system" fn d_get_data(this: *mut DataObj, f: *const FormatEtc, m: *mut StgMedium) -> Hresult {
    // SAFETY: a live DataObj; the medium the system's to fill; a moveable block of at
    // least one byte holding the entry's bytes.
    unsafe {
        let o = &*this;
        let Some(i) = find(&o.entries, f) else { return DV_E_FORMATETC };
        let bytes = &o.entries[i].1;
        let g = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
        if g.is_null() {
            return E_OUTOFMEMORY;
        }
        let p = GlobalLock(g) as *mut u8;
        if !p.is_null() {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            GlobalUnlock(g);
        }
        (*m).tymed = TYMED_HGLOBAL;
        (*m).hglobal = g;
        (*m).unk_for_release = null_mut();
        S_OK
    }
}

unsafe extern "system" fn d_not_impl2(_: *mut DataObj, _: *const FormatEtc, _: *mut StgMedium) -> Hresult {
    E_NOTIMPL
}

unsafe extern "system" fn d_query(this: *mut DataObj, f: *const FormatEtc) -> Hresult {
    // SAFETY: a live DataObj.
    if unsafe { find(&(&*this).entries, f).is_some() } { S_OK } else { DV_E_FORMATETC }
}

unsafe extern "system" fn d_canonical(_: *mut DataObj, _: *const FormatEtc, out: *mut FormatEtc) -> Hresult {
    if !out.is_null() {
        // SAFETY: the system's FORMATETC to write.
        unsafe { (*out).ptd = null_mut() };
    }
    E_NOTIMPL
}

/// What the shell keeps on the object while it drags it -- its drag image, what the drop
/// did -- is kept, as it asks.
unsafe extern "system" fn d_set_data(this: *mut DataObj, f: *const FormatEtc, m: *mut StgMedium, release: i32) -> Hresult {
    if f.is_null() || m.is_null() {
        return E_NOTIMPL;
    }
    // SAFETY: the system's FORMATETC and STGMEDIUM for the call; the block read within its
    // size while locked; released when the call says the object owns it.
    unsafe {
        let ff = *f;
        if ff.tymed & TYMED_HGLOBAL == 0 || (*m).tymed != TYMED_HGLOBAL {
            return E_NOTIMPL;
        }
        let mut bytes = Vec::new();
        let p = GlobalLock((*m).hglobal) as *const u8;
        if !p.is_null() {
            bytes = core::slice::from_raw_parts(p, GlobalSize((*m).hglobal)).to_vec();
            GlobalUnlock((*m).hglobal);
        }
        let es = &mut (&mut *this).entries;
        match es.iter_mut().find(|e| e.0 == ff.cf) {
            Some(e) => e.1 = bytes,
            None => es.push((ff.cf, bytes)),
        }
        if release != 0 {
            ReleaseStgMedium(m);
        }
    }
    S_OK
}

unsafe extern "system" fn d_enum(this: *mut DataObj, dir: u32, out: *mut Obj) -> Hresult {
    if dir != DATADIR_GET {
        return E_NOTIMPL;
    }
    // SAFETY: a live DataObj; the shell's enumerator copies the array.
    unsafe {
        let fs: Vec<FormatEtc> = (&*this).entries.iter().map(|e| FormatEtc { cf: e.0, ptd: null_mut(), aspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL }).collect();
        SHCreateStdEnumFmtEtc(fs.len() as u32, if fs.is_empty() { null() } else { fs.as_ptr() }, out)
    }
}

unsafe extern "system" fn d_advise(_: *mut DataObj, _: *const FormatEtc, _: u32, _: Obj, _: *mut u32) -> Hresult {
    OLE_E_ADVISENOTSUPPORTED
}

unsafe extern "system" fn d_unadvise(_: *mut DataObj, _: u32) -> Hresult {
    OLE_E_ADVISENOTSUPPORTED
}

unsafe extern "system" fn d_enum_advise(_: *mut DataObj, _: *mut Obj) -> Hresult {
    OLE_E_ADVISENOTSUPPORTED
}

#[repr(C)]
struct SourceVtbl {
    qi: unsafe extern "system" fn(*mut SourceObj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut SourceObj) -> u32,
    release: unsafe extern "system" fn(*mut SourceObj) -> u32,
    query_continue: unsafe extern "system" fn(*mut SourceObj, i32, u32) -> Hresult,
    give_feedback: unsafe extern "system" fn(*mut SourceObj, u32) -> Hresult,
}

#[repr(C)]
struct SourceObj {
    vtbl: *const SourceVtbl,
    refs: AtomicU32,
}

static SOURCE_VTBL: SourceVtbl = SourceVtbl { qi: s_qi, add_ref: s_add_ref, release: s_release, query_continue: s_continue, give_feedback: s_feedback };

unsafe extern "system" fn s_qi(this: *mut SourceObj, iid: *const Guid, out: *mut Obj) -> Hresult {
    if same(&IID_IUNKNOWN, iid) || same(&IID_IDROPSOURCE, iid) {
        // SAFETY: a live SourceObj; `out` the system's.
        unsafe {
            (*this).refs.fetch_add(1, Ordering::AcqRel);
            *out = this as Obj;
        }
        return S_OK;
    }
    // SAFETY: as above.
    unsafe { *out = null_mut() };
    E_NOINTERFACE
}

unsafe extern "system" fn s_add_ref(this: *mut SourceObj) -> u32 {
    // SAFETY: a live SourceObj.
    unsafe { (*this).refs.fetch_add(1, Ordering::AcqRel) + 1 }
}

unsafe extern "system" fn s_release(this: *mut SourceObj) -> u32 {
    // SAFETY: a live SourceObj; at 0 back into its Box, once.
    unsafe {
        let r = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if r == 0 {
            drop(Box::from_raw(this));
        }
        r
    }
}

/// Escape cancels; letting go of the button that is dragging drops.
unsafe extern "system" fn s_continue(_: *mut SourceObj, escape: i32, keys: u32) -> Hresult {
    if escape != 0 {
        return DRAGDROP_S_CANCEL;
    }
    if keys & (MK_LBUTTON | MK_RBUTTON | MK_MBUTTON) == 0 {
        return DRAGDROP_S_DROP;
    }
    S_OK
}

unsafe extern "system" fn s_feedback(_: *mut SourceObj, _: u32) -> Hresult {
    DRAGDROP_S_USEDEFAULTCURSORS
}

/// Whether a mouse button is held right now (GetAsyncKeyState).
pub fn any_button_held() -> bool {
    // SAFETY: plain queries.
    unsafe { ((GetAsyncKeyState(0x01) as u16 | GetAsyncKeyState(0x02) as u16 | GetAsyncKeyState(0x04) as u16) & 0x8000) != 0 }
}

/// DoDragDrop with a data object made elsewhere ([`crate::dataobj::DataObject`]: one of
/// An app's device items, on its own thread), as do_drag_drop.
pub fn do_drag_drop_object(data: &crate::dataobj::DataObject, allowed: u32, live: &mut dyn FnMut(usize)) -> (bool, u32) {
    let src = Box::into_raw(Box::new(SourceObj { vtbl: &SOURCE_VTBL, refs: AtomicU32::new(1) }));
    live(data.identity());
    let mut effect = DROPEFFECT_NONE;
    // SAFETY: the caller's live data object (its reference held for the call) and a drop
    // source of ours holding one reference, let go of after the (modal) call.
    let hr = unsafe { DoDragDrop(data.0.0, src as Obj, allowed, &mut effect) };
    live(0);
    // SAFETY: the reference made above.
    unsafe { s_release(src) };
    let dropped = hr == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE;
    (dropped, if dropped { effect & (DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) } else { DROPEFFECT_NONE })
}

/// DoDragDrop with a data object of `entries` (format, bytes) and a drop source of ours,
/// modal until the drag ends. `live` is told the data object's identity while the drag is
/// out (what a drop target of ours compares with [`DataView::is`]). Answers (dropped, the
/// effect it was taken with).
pub fn do_drag_drop(entries: Vec<(u16, Vec<u8>)>, allowed: u32, live: &mut dyn FnMut(usize)) -> (bool, u32) {
    let data = Box::into_raw(Box::new(DataObj { vtbl: &DATA_VTBL, refs: AtomicU32::new(1), entries }));
    let src = Box::into_raw(Box::new(SourceObj { vtbl: &SOURCE_VTBL, refs: AtomicU32::new(1) }));
    live(data as usize);
    let mut effect = DROPEFFECT_NONE;
    // SAFETY: two objects of ours, each starting with its vtable pointer and holding one
    // reference, which is let go of after the (modal) call.
    let hr = unsafe { DoDragDrop(data as Obj, src as Obj, allowed, &mut effect) };
    live(0);
    // SAFETY: the references made above.
    unsafe {
        d_release(data);
        s_release(src);
    }
    let dropped = hr == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE;
    (dropped, if dropped { effect & (DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) } else { DROPEFFECT_NONE })
}
