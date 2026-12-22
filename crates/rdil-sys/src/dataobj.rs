//! A data object of ours over a safe [`DataSource`] (an app's devclip, D95): the formats it
//! offers, each asked for as bytes or as a stream ([`StreamSource`], served as an IStream:
//! FILECONTENTS of virtual files), what other programs SetData on it kept and handed back.
//! For the clipboard (OleSetClipboard) and for a drag ([`crate::dragdrop::do_drag_drop_object`]).
//!
//! The two COM servers are hand vtables as dragdrop.rs's (D68; UNSAFE_LEDGER row 34): a
//! `Box` whose first field is the vtable pointer, counted, freed at 0. An object is used on
//! the thread it was made on (an STA: [`crate::sta::StaThread`]); another thread gets it
//! through [`DataObject::marshal`], and its calls come back to that thread.
//!
//! The source is asked with `&self`: an answer that waits (a copy for a paste) may run other
//! work on the thread meanwhile, which may ask the same object again.

use crate::com::{Com, Guid, Hresult, Obj, slot};
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering};
use std::cell::{Cell, RefCell};

pub const TYMED_HGLOBAL: u32 = 1;
pub const TYMED_ISTREAM: u32 = 4;
pub const CF_HDROP: u16 = 15;

pub const S_OK: Hresult = 0;
const S_FALSE: Hresult = 1;
pub const E_FAIL: Hresult = 0x8000_4005_u32 as i32;
pub const E_ABORT: Hresult = 0x8000_4004_u32 as i32;
pub const E_OUTOFMEMORY: Hresult = 0x8007_000E_u32 as i32;
const E_INVALIDARG: Hresult = 0x8007_0057_u32 as i32;
const E_NOINTERFACE: Hresult = 0x8000_4002_u32 as i32;
const E_NOTIMPL: Hresult = 0x8000_4001_u32 as i32;
const E_UNEXPECTED: Hresult = 0x8000_FFFF_u32 as i32;
pub const DV_E_FORMATETC: Hresult = 0x8004_0064_u32 as i32;
pub const DV_E_LINDEX: Hresult = 0x8004_0068_u32 as i32;
const DV_E_TYMED: Hresult = 0x8004_0069_u32 as i32;
const OLE_E_ADVISENOTSUPPORTED: Hresult = 0x8004_0003_u32 as i32;
pub const STG_E_FILENOTFOUND: Hresult = 0x8003_0002_u32 as i32;
const STG_E_ACCESSDENIED: Hresult = 0x8003_0005_u32 as i32;
const STG_E_INVALIDFUNCTION: Hresult = 0x8003_0001_u32 as i32;
const STG_E_INVALIDPOINTER: Hresult = 0x8003_0009_u32 as i32;
const STG_E_MEDIUMFULL: Hresult = 0x8003_0070_u32 as i32;
const STG_E_READFAULT: Hresult = 0x8003_001E_u32 as i32;
const DVASPECT_CONTENT: u32 = 1;
const DATADIR_GET: u32 = 1;
const GHND: u32 = 0x0042;

const IID_IUNKNOWN: Guid = Guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IDATAOBJECT: Guid = Guid(0x0000_010E, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_ISTREAM: Guid = Guid(0x0000_000C, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_ISEQUENTIALSTREAM: Guid = Guid(0x0c73_3a30, 0x2a1c, 0x11ce, [0xad, 0xe5, 0x00, 0xaa, 0x00, 0x44, 0x77, 0x3d]);

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FormatEtc {
    pub(crate) cf: u16,
    pub(crate) ptd: *mut c_void,
    pub(crate) aspect: u32,
    pub(crate) lindex: i32,
    pub(crate) tymed: u32,
}

#[repr(C)]
pub(crate) struct StgMedium {
    pub(crate) tymed: u32,
    /// the HGLOBAL, or the IStream, by `tymed`
    pub(crate) hglobal: *mut c_void,
    pub(crate) unk_for_release: Obj,
}

/// STATSTG.
#[repr(C)]
struct StatStg {
    name: *mut u16,
    kind: u32,
    size: u64,
    mtime: [u32; 2],
    ctime: [u32; 2],
    atime: [u32; 2],
    mode: u32,
    locks: u32,
    clsid: Guid,
    state: u32,
    reserved: u32,
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn ReleaseStgMedium(m: *mut StgMedium);
    fn CoMarshalInterThreadInterfaceInStream(iid: *const Guid, unk: Obj, out: *mut Obj) -> Hresult;
    fn CoGetInterfaceAndReleaseStream(stream: Obj, iid: *const Guid, out: *mut Obj) -> Hresult;
    fn OleSetClipboard(data: Obj) -> Hresult;
    fn OleIsCurrentClipboard(data: Obj) -> Hresult;
    fn CoTaskMemAlloc(n: usize) -> *mut c_void;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHCreateStdEnumFmtEtc(n: u32, fmts: *const FormatEtc, out: *mut Obj) -> Hresult;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, n: usize) -> *mut c_void;
    fn GlobalLock(h: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(h: *mut c_void) -> i32;
    fn GlobalSize(h: *mut c_void) -> usize;
    fn GlobalFree(h: *mut c_void) -> *mut c_void;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetClipboardOwner() -> *mut c_void;
    fn GetOpenClipboardWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(h: *mut c_void, pid: *mut u32) -> u32;
}

fn same(a: &Guid, b: *const Guid) -> bool {
    // SAFETY: the system hands a valid IID pointer to QueryInterface.
    !b.is_null() && unsafe { *b == *a }
}

/// A new moveable block holding `bytes` (at least one byte); null when none could be had.
fn global_of(bytes: &[u8]) -> *mut c_void {
    // SAFETY: a block of at least the bytes' length, written while locked.
    unsafe {
        let h = GlobalAlloc(GHND, bytes.len().max(1));
        if h.is_null() || bytes.is_empty() {
            return h;
        }
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            GlobalFree(h);
            return null_mut();
        }
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        GlobalUnlock(h);
        h
    }
}

/// A block's bytes, whole; None when it cannot be locked.
///
/// # Safety
/// `h` is an HGLOBAL.
pub(crate) unsafe fn bytes_of(h: *mut c_void) -> Option<Vec<u8>> {
    // SAFETY: read within GlobalSize while locked.
    unsafe {
        let n = GlobalSize(h);
        let p = GlobalLock(h) as *const u8;
        if p.is_null() {
            return None;
        }
        let out = core::slice::from_raw_parts(p, n).to_vec();
        GlobalUnlock(h);
        Some(out)
    }
}

/// A format offered: a clipboard format in a medium (TYMED_*).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub cf: u16,
    pub tymed: u32,
}

/// What GetData answers with.
pub enum Medium {
    Bytes(Vec<u8>),
    Stream(Box<dyn StreamSource>),
}

/// What a data object of ours offers, asked on its thread.
pub trait DataSource {
    /// The formats EnumFormatEtc lists (what SetData kept comes after them).
    fn formats(&self) -> Vec<Format>;
    /// QueryGetData: whether `cf` is had in one of `tymed`'s media.
    fn offers(&self, cf: u16, tymed: u32) -> bool {
        self.formats().iter().any(|f| f.cf == cf && f.tymed & tymed != 0)
    }
    /// GetData: `cf` in one of `tymed`'s media, item `lindex` (FILECONTENTS'). Err:
    /// DV_E_FORMATETC when it is none of the source's (what SetData kept is looked in then),
    /// or the failure to answer with.
    fn get(&self, cf: u16, tymed: u32, lindex: i32) -> Result<Medium, Hresult>;
}

/// A stream's bytes, read where they are asked for.
pub trait StreamSource {
    fn size(&self) -> u64;
    /// what Stat names it
    fn name(&self) -> Vec<u16>;
    /// Up to `buf.len()` bytes at `pos` (less than the size): how many (0 only at its end);
    /// Err when they cannot be read.
    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> std::io::Result<usize>;
}

// ---- the data object ----

/// What SetData kept.
enum Stored {
    Bytes(Vec<u8>),
    Stream(Com),
}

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
    source: Box<dyn DataSource>,
    stored: RefCell<Vec<(FormatEtc, Stored)>>,
}

static DATA_VTBL: DataVtbl = DataVtbl { qi: d_qi, add_ref: d_add_ref, release: d_release, get_data: d_get_data, get_data_here: d_get_data_here, query_get_data: d_query, get_canonical: d_canonical, set_data: d_set_data, enum_format: d_enum, d_advise, d_unadvise, enum_d_advise: d_enum_advise };

unsafe extern "system" fn d_qi(this: *mut DataObj, iid: *const Guid, out: *mut Obj) -> Hresult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    if same(&IID_IUNKNOWN, iid) || same(&IID_IDATAOBJECT, iid) {
        // SAFETY: a live DataObj; `out` the caller's.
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

/// A stream of ours, counted once (the medium's).
fn stream_obj(src: Box<dyn StreamSource>) -> Obj {
    Box::into_raw(Box::new(StreamObj { vtbl: &STREAM_VTBL, refs: AtomicU32::new(1), src: RefCell::new(src), pos: Cell::new(0) })) as Obj
}

unsafe extern "system" fn d_get_data(this: *mut DataObj, f: *const FormatEtc, m: *mut StgMedium) -> Hresult {
    if f.is_null() || m.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: a live DataObj, held by one more count for the call (the source may run other
    // work meanwhile, which may let go of it); the system's FORMATETC and the medium to fill.
    unsafe {
        d_add_ref(this);
        let ff = *f;
        *m = StgMedium { tymed: 0, hglobal: null_mut(), unk_for_release: null_mut() };
        let o = &*this;
        let hr = match o.source.get(ff.cf, ff.tymed, ff.lindex) {
            Ok(Medium::Bytes(b)) => {
                let h = global_of(&b);
                if h.is_null() {
                    E_OUTOFMEMORY
                } else {
                    (*m).tymed = TYMED_HGLOBAL;
                    (*m).hglobal = h;
                    S_OK
                }
            }
            Ok(Medium::Stream(s)) => {
                (*m).tymed = TYMED_ISTREAM;
                (*m).hglobal = stream_obj(s);
                S_OK
            }
            Err(hr) if hr != DV_E_FORMATETC => hr,
            Err(_) => {
                // what SetData kept, in a medium it was asked for
                match o.stored.try_borrow() {
                    Ok(stored) => match stored.iter().find(|(sf, _)| sf.cf == ff.cf && sf.tymed & ff.tymed != 0) {
                        Some((_, Stored::Bytes(b))) => {
                            let h = global_of(b);
                            if h.is_null() {
                                E_OUTOFMEMORY
                            } else {
                                (*m).tymed = TYMED_HGLOBAL;
                                (*m).hglobal = h;
                                S_OK
                            }
                        }
                        Some((_, Stored::Stream(s))) => {
                            let c = s.clone();
                            (*m).tymed = TYMED_ISTREAM;
                            (*m).hglobal = c.0;
                            core::mem::forget(c); // (the medium's count)
                            S_OK
                        }
                        None => DV_E_FORMATETC,
                    },
                    Err(_) => E_UNEXPECTED,
                }
            }
        };
        d_release(this);
        hr
    }
}

unsafe extern "system" fn d_get_data_here(_: *mut DataObj, _: *const FormatEtc, _: *mut StgMedium) -> Hresult {
    E_NOTIMPL
}

unsafe extern "system" fn d_query(this: *mut DataObj, f: *const FormatEtc) -> Hresult {
    if f.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: a live DataObj; the system's FORMATETC.
    unsafe {
        let ff = *f;
        let o = &*this;
        if o.source.offers(ff.cf, ff.tymed) {
            return S_OK;
        }
        let kept = o.stored.try_borrow().is_ok_and(|s| s.iter().any(|(sf, _)| sf.cf == ff.cf && sf.tymed & ff.tymed != 0));
        if kept { S_OK } else { DV_E_FORMATETC }
    }
}

unsafe extern "system" fn d_canonical(_: *mut DataObj, _: *const FormatEtc, out: *mut FormatEtc) -> Hresult {
    if !out.is_null() {
        // SAFETY: the system's FORMATETC to write.
        unsafe { (*out).ptd = null_mut() };
    }
    E_NOTIMPL
}

/// What the shell puts on a drag (its picture, what the drop did): kept, and handed back.
unsafe extern "system" fn d_set_data(this: *mut DataObj, f: *const FormatEtc, m: *mut StgMedium, release: i32) -> Hresult {
    if f.is_null() || m.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: a live DataObj; the system's FORMATETC and STGMEDIUM for the call, read by its
    // tymed; released when the call gives it to us.
    unsafe {
        let ff = *f;
        let kept = match (*m).tymed {
            TYMED_HGLOBAL => match bytes_of((*m).hglobal) {
                Some(b) => Stored::Bytes(b),
                None => return E_OUTOFMEMORY,
            },
            TYMED_ISTREAM if !(*m).hglobal.is_null() => match Com::borrowed((*m).hglobal) {
                Some(c) => Stored::Stream(c),
                None => return DV_E_TYMED,
            },
            _ => return DV_E_TYMED,
        };
        if release != 0 {
            ReleaseStgMedium(m);
        }
        let Ok(mut stored) = (*this).stored.try_borrow_mut() else { return E_UNEXPECTED };
        stored.retain(|(sf, _)| sf.cf != ff.cf);
        stored.push((FormatEtc { ptd: null_mut(), ..ff }, kept));
    }
    S_OK
}

unsafe extern "system" fn d_enum(this: *mut DataObj, dir: u32, out: *mut Obj) -> Hresult {
    if dir != DATADIR_GET {
        return E_NOTIMPL;
    }
    // SAFETY: a live DataObj; the shell's enumerator copies the array.
    unsafe {
        let o = &*this;
        let mut fs: Vec<FormatEtc> = o.source.formats().iter().map(|f| FormatEtc { cf: f.cf, ptd: null_mut(), aspect: DVASPECT_CONTENT, lindex: -1, tymed: f.tymed }).collect();
        if let Ok(s) = o.stored.try_borrow() {
            fs.extend(s.iter().map(|(f, _)| *f));
        }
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

// ---- the stream ----

#[repr(C)]
struct StreamVtbl {
    qi: unsafe extern "system" fn(*mut StreamObj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut StreamObj) -> u32,
    release: unsafe extern "system" fn(*mut StreamObj) -> u32,
    read: unsafe extern "system" fn(*mut StreamObj, *mut c_void, u32, *mut u32) -> Hresult,
    write: unsafe extern "system" fn(*mut StreamObj, *const c_void, u32, *mut u32) -> Hresult,
    seek: unsafe extern "system" fn(*mut StreamObj, i64, u32, *mut u64) -> Hresult,
    set_size: unsafe extern "system" fn(*mut StreamObj, u64) -> Hresult,
    copy_to: unsafe extern "system" fn(*mut StreamObj, Obj, u64, *mut u64, *mut u64) -> Hresult,
    commit: unsafe extern "system" fn(*mut StreamObj, u32) -> Hresult,
    revert: unsafe extern "system" fn(*mut StreamObj) -> Hresult,
    lock_region: unsafe extern "system" fn(*mut StreamObj, u64, u64, u32) -> Hresult,
    unlock_region: unsafe extern "system" fn(*mut StreamObj, u64, u64, u32) -> Hresult,
    stat: unsafe extern "system" fn(*mut StreamObj, *mut StatStg, u32) -> Hresult,
    clone: unsafe extern "system" fn(*mut StreamObj, *mut Obj) -> Hresult,
}

#[repr(C)]
struct StreamObj {
    vtbl: *const StreamVtbl,
    refs: AtomicU32,
    src: RefCell<Box<dyn StreamSource>>,
    pos: Cell<u64>,
}

static STREAM_VTBL: StreamVtbl = StreamVtbl { qi: s_qi, add_ref: s_add_ref, release: s_release, read: s_read, write: s_write, seek: s_seek, set_size: s_set_size, copy_to: s_copy_to, commit: s_commit, revert: s_commit0, lock_region: s_lock, unlock_region: s_lock, stat: s_stat, clone: s_clone };

unsafe extern "system" fn s_qi(this: *mut StreamObj, iid: *const Guid, out: *mut Obj) -> Hresult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    if same(&IID_IUNKNOWN, iid) || same(&IID_ISTREAM, iid) || same(&IID_ISEQUENTIALSTREAM, iid) {
        // SAFETY: a live StreamObj; `out` the caller's.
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

unsafe extern "system" fn s_add_ref(this: *mut StreamObj) -> u32 {
    // SAFETY: a live StreamObj.
    unsafe { (*this).refs.fetch_add(1, Ordering::AcqRel) + 1 }
}

unsafe extern "system" fn s_release(this: *mut StreamObj) -> u32 {
    // SAFETY: a live StreamObj; at 0 back into its Box, once.
    unsafe {
        let r = (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if r == 0 {
            drop(Box::from_raw(this));
        }
        r
    }
}

/// Up to `buf.len()` bytes from the stream's position on, moved past them: (how many, the
/// answer). A read that fails is S_OK with what came before it, STG_E_READFAULT with none.
fn read_into(o: &StreamObj, buf: &mut [u8]) -> (usize, Hresult) {
    let Ok(mut src) = o.src.try_borrow_mut() else { return (0, E_UNEXPECTED) };
    let size = src.size();
    let mut done = 0;
    while done < buf.len() && o.pos.get() < size {
        let want = (buf.len() - done).min((size - o.pos.get()).min(usize::MAX as u64) as usize);
        match src.read_at(o.pos.get(), &mut buf[done..done + want]) {
            Ok(0) => break,
            Ok(n) => {
                let n = n.min(want);
                done += n;
                o.pos.set(o.pos.get() + n as u64);
            }
            Err(_) => return (done, if done > 0 { S_OK } else { STG_E_READFAULT }),
        }
    }
    (done, if done < buf.len() { S_FALSE } else { S_OK })
}

unsafe extern "system" fn s_read(this: *mut StreamObj, pv: *mut c_void, cb: u32, read: *mut u32) -> Hresult {
    if pv.is_null() && cb > 0 {
        return STG_E_INVALIDPOINTER;
    }
    // SAFETY: a live StreamObj; the caller's buffer of `cb` bytes.
    unsafe {
        let buf: &mut [u8] = if cb == 0 { &mut [] } else { core::slice::from_raw_parts_mut(pv as *mut u8, cb as usize) };
        let (n, hr) = read_into(&*this, buf);
        if !read.is_null() {
            *read = n as u32;
        }
        hr
    }
}

unsafe extern "system" fn s_write(_: *mut StreamObj, _: *const c_void, _: u32, _: *mut u32) -> Hresult {
    STG_E_ACCESSDENIED
}

unsafe extern "system" fn s_seek(this: *mut StreamObj, mv: i64, origin: u32, now: *mut u64) -> Hresult {
    // SAFETY: a live StreamObj; `now` the caller's or null.
    unsafe {
        let o = &*this;
        let Ok(size) = o.src.try_borrow().map(|s| s.size()) else { return E_UNEXPECTED };
        // (an origin that is none of the three is refused, as IStream says)
        let base = match origin {
            0 => 0i128,
            1 => o.pos.get() as i128,
            2 => size as i128,
            _ => return STG_E_INVALIDFUNCTION,
        };
        let to = base + mv as i128;
        if to < 0 || to > u64::MAX as i128 {
            return STG_E_INVALIDFUNCTION;
        }
        o.pos.set(to as u64);
        if !now.is_null() {
            *now = to as u64;
        }
    }
    S_OK
}

unsafe extern "system" fn s_set_size(_: *mut StreamObj, _: u64) -> Hresult {
    STG_E_ACCESSDENIED
}

unsafe extern "system" fn s_copy_to(this: *mut StreamObj, to: Obj, cb: u64, read: *mut u64, written: *mut u64) -> Hresult {
    if to.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    // What was read and what was written, each as it was: a failed or short write is the
    // caller's error.
    let (mut left, mut got_total, mut put_total, mut hr) = (cb, 0u64, 0u64, S_OK);
    let mut tmp = vec![0u8; 1 << 20];
    // SAFETY: a live StreamObj; `to` the caller's stream, written through
    // ISequentialStream::Write (slot 4); the out counts the caller's or null.
    unsafe {
        while left > 0 {
            let n = (left.min(tmp.len() as u64)) as usize;
            let (got, rh) = read_into(&*this, &mut tmp[..n]);
            if rh < 0 {
                hr = rh;
                break;
            }
            if got == 0 {
                break;
            }
            got_total += got as u64;
            let mut put = 0u32;
            let wh = slot::<unsafe extern "system" fn(Obj, *const c_void, u32, *mut u32) -> Hresult>(to, 4)(to, tmp.as_ptr() as *const c_void, got as u32, &mut put);
            put_total += put as u64;
            if wh < 0 || (put as usize) < got {
                hr = if wh < 0 { wh } else { STG_E_MEDIUMFULL };
                break;
            }
            left -= got as u64;
        }
        if !read.is_null() {
            *read = got_total;
        }
        if !written.is_null() {
            *written = put_total;
        }
    }
    hr
}

unsafe extern "system" fn s_commit(_: *mut StreamObj, _: u32) -> Hresult {
    S_OK
}

unsafe extern "system" fn s_commit0(_: *mut StreamObj) -> Hresult {
    S_OK
}

unsafe extern "system" fn s_lock(_: *mut StreamObj, _: u64, _: u64, _: u32) -> Hresult {
    STG_E_INVALIDFUNCTION
}

unsafe extern "system" fn s_stat(this: *mut StreamObj, s: *mut StatStg, flag: u32) -> Hresult {
    const STATFLAG_NONAME: u32 = 1;
    const STGTY_STREAM: u32 = 2;
    if s.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    // SAFETY: a live StreamObj; the caller's STATSTG; the name in CoTaskMem, the caller's to
    // free.
    unsafe {
        let Ok(src) = (*this).src.try_borrow() else { return E_UNEXPECTED };
        let mut name = null_mut();
        if flag & STATFLAG_NONAME == 0 {
            let w = src.name();
            let p = CoTaskMemAlloc((w.len() + 1) * 2) as *mut u16;
            if !p.is_null() {
                core::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                *p.add(w.len()) = 0;
                name = p;
            }
        }
        *s = StatStg { name, kind: STGTY_STREAM, size: src.size(), mtime: [0; 2], ctime: [0; 2], atime: [0; 2], mode: 0, locks: 0, clsid: Guid::default(), state: 0, reserved: 0 };
    }
    S_OK
}

unsafe extern "system" fn s_clone(_: *mut StreamObj, out: *mut Obj) -> Hresult {
    if !out.is_null() {
        // SAFETY: the caller's.
        unsafe { *out = null_mut() };
    }
    E_NOTIMPL
}

// ---- the safe surface ----

/// A data object (ours, or one made elsewhere), as a reference the thread that has it uses.
pub struct DataObject(pub(crate) Com);

impl DataObject {
    /// One of ours over `source`, living on this thread.
    pub fn new(source: Box<dyn DataSource>) -> DataObject {
        let p = Box::into_raw(Box::new(DataObj { vtbl: &DATA_VTBL, refs: AtomicU32::new(1), source, stored: RefCell::new(Vec::new()) }));
        DataObject(Com(p as Obj))
    }

    /// For another thread: a reference it unmarshals there, whose calls come back here.
    pub fn marshal(&self) -> Option<Marshaled> {
        let mut s = null_mut();
        // SAFETY: a live object; the marshaling stream is ours.
        let hr = unsafe { CoMarshalInterThreadInterfaceInStream(&IID_IDATAOBJECT, self.0.0, &mut s) };
        Com::made(hr, s).ok().map(Marshaled)
    }

    /// Who it is, as do_drag_drop_object's `live` tells it and DataView::is compares.
    pub fn identity(&self) -> usize {
        self.0.0 as usize
    }

    /// What it carries, read for the length of the call.
    pub fn view<R>(&self, f: impl FnOnce(&crate::dragdrop::DataView) -> R) -> R {
        f(&crate::dragdrop::DataView::of(self.0.0))
    }

    /// Put on the clipboard (OLE's; another program may read it until replaced).
    pub fn set_clipboard(&self) -> Hresult {
        // SAFETY: a live object; OLE keeps its own reference.
        unsafe { OleSetClipboard(self.0.0) }
    }

    /// Whether the clipboard still holds this one.
    pub fn is_current_clipboard(&self) -> bool {
        // SAFETY: a live object.
        unsafe { OleIsCurrentClipboard(self.0.0) == S_OK }
    }
}

/// A data object marshaled for another thread: unmarshaled there once.
pub struct Marshaled(Com);

// SAFETY: the marshaling stream CoMarshalInterThreadInterfaceInStream makes is the one COM
// means to be handed to another thread of the process (it is free-threaded; UNSAFE_LEDGER
// row 34).
unsafe impl Send for Marshaled {}

impl Marshaled {
    /// The data object, for this thread.
    pub fn unmarshal(self) -> Option<DataObject> {
        let s = self.0.0;
        core::mem::forget(self); // (the call releases the stream)
        let mut p = null_mut();
        // SAFETY: the stream made by marshal(), released by this call whatever it answers.
        let hr = unsafe { CoGetInterfaceAndReleaseStream(s, &IID_IDATAOBJECT, &mut p) };
        Com::made(hr, p).ok().map(DataObject)
    }
}

/// The clipboard emptied of OLE's object (OleSetClipboard(NULL)).
pub fn clear_clipboard() -> Hresult {
    // SAFETY: a plain call.
    unsafe { OleSetClipboard(null_mut()) }
}

/// The clipboard's owner window, as a number (0: none): it changes whenever something else
/// is put there.
pub fn clipboard_owner() -> isize {
    // SAFETY: a plain query.
    unsafe { GetClipboardOwner() as isize }
}

/// The process whose window has the clipboard open now (0: none, or not known).
pub fn open_clipboard_process() -> u32 {
    // SAFETY: plain queries; a pid to write.
    unsafe {
        let w = GetOpenClipboardWindow();
        let mut pid = 0;
        if !w.is_null() {
            GetWindowThreadProcessId(w, &mut pid);
        }
        pid
    }
}

/// The process of the window in front (0: none).
pub fn foreground_process() -> u32 {
    let w = crate::win::foreground();
    if w.is_null() { 0 } else { crate::win::window_process(w) }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bytes(Vec<u8>);

    impl StreamSource for Bytes {
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
        fn name(&self) -> Vec<u16> {
            "b.bin".encode_utf16().collect()
        }
        fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(7).min(self.0.len() - pos as usize); // in small pieces
            buf[..n].copy_from_slice(&self.0[pos as usize..pos as usize + n]);
            Ok(n)
        }
    }

    struct Src;

    const CF_TEST: u16 = 0xC123;

    impl DataSource for Src {
        fn formats(&self) -> Vec<Format> {
            vec![Format { cf: CF_TEST, tymed: TYMED_HGLOBAL }, Format { cf: CF_TEST + 1, tymed: TYMED_ISTREAM }]
        }
        fn get(&self, cf: u16, tymed: u32, lindex: i32) -> Result<Medium, Hresult> {
            match cf {
                CF_TEST if tymed & TYMED_HGLOBAL != 0 => Ok(Medium::Bytes(b"hello".to_vec())),
                c if c == CF_TEST + 1 && tymed & TYMED_ISTREAM != 0 => {
                    if lindex != 0 {
                        return Err(DV_E_LINDEX);
                    }
                    Ok(Medium::Stream(Box::new(Bytes((0..100u8).collect()))))
                }
                _ => Err(DV_E_FORMATETC),
            }
        }
    }

    type GetData = unsafe extern "system" fn(Obj, *const FormatEtc, *mut StgMedium) -> Hresult;
    type SetData = unsafe extern "system" fn(Obj, *const FormatEtc, *mut StgMedium, i32) -> Hresult;

    #[test]
    fn served_and_marshaled() {
        let sta = crate::sta::StaThread::start("dataobj-test").unwrap();
        let m = sta.run(|| DataObject::new(Box::new(Src)).marshal()).unwrap().unwrap();
        let _ap = crate::com::Apartment::new();
        let d = m.unmarshal().unwrap();
        assert_eq!(d.view(|v| v.bytes(CF_TEST)), Some(b"hello".to_vec()));
        // SAFETY: the test's own calls through the proxy, by the IDataObject and IStream
        // slots; every medium released.
        unsafe {
            let mut f = FormatEtc { cf: CF_TEST + 1, ptd: null_mut(), aspect: DVASPECT_CONTENT, lindex: 0, tymed: TYMED_ISTREAM };
            let mut med = StgMedium { tymed: 0, hglobal: null_mut(), unk_for_release: null_mut() };
            assert_eq!(slot::<GetData>(d.0.0, 3)(d.0.0, &f, &mut med), S_OK);
            assert_eq!(med.tymed, TYMED_ISTREAM);
            let s = med.hglobal;
            let mut buf = [0u8; 64];
            let mut got = 0u32;
            assert_eq!(slot::<unsafe extern "system" fn(Obj, *mut c_void, u32, *mut u32) -> Hresult>(s, 3)(s, buf.as_mut_ptr() as *mut c_void, 64, &mut got), S_OK);
            assert_eq!(got, 64);
            assert_eq!(buf[63], 63);
            assert_eq!(slot::<unsafe extern "system" fn(Obj, *mut c_void, u32, *mut u32) -> Hresult>(s, 3)(s, buf.as_mut_ptr() as *mut c_void, 64, &mut got), S_FALSE);
            assert_eq!((got, buf[35]), (36, 99));
            ReleaseStgMedium(&mut med);
            f.lindex = 3;
            assert_eq!(slot::<GetData>(d.0.0, 3)(d.0.0, &f, &mut med), DV_E_LINDEX);
            // SetData kept and handed back
            let mut put = StgMedium { tymed: TYMED_HGLOBAL, hglobal: global_of(&5u32.to_le_bytes()), unk_for_release: null_mut() };
            let pf = FormatEtc { cf: 0xC200, ptd: null_mut(), aspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL };
            assert_eq!(slot::<SetData>(d.0.0, 7)(d.0.0, &pf, &mut put, 1), S_OK);
        }
        assert_eq!(d.view(|v| v.bytes(0xC200)), Some(5u32.to_le_bytes().to_vec()));
        drop(d);
        sta.quit();
    }
}
