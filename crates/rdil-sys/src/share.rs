//! Windows' share UI for a desktop window (DIL's dil_platform_win32.cpp share_items_hook),
//! over WinRT's raw ABI: IDataTransferManagerInterop::GetForWindow, a DataRequested
//! handler, ShowShareUIForWindow. Text goes as text and each file as a StorageFile.
//!
//! DIL looks the files up by path inside the DataRequested handler, under a deferral; here
//! they are looked up before the UI is asked for (the lookups are quick, and the handler
//! then has nothing to wait on), which hands the same package over.

use crate::ble::{Handler, borrowed, subscribe, wait_obj};
use crate::com::{Com, Guid, Hresult, Obj, slot};
use crate::winrt::{HString, call_str, factory, g, get_obj, query};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const CLASS_DTM: &str = "Windows.ApplicationModel.DataTransfer.DataTransferManager";
const CLASS_STORAGE_FILE: &str = "Windows.Storage.StorageFile";

// From the Windows SDK's headers (tools/winrt/iface.py; ShObjIdl_core.h for the interop).
const IID_DTM_INTEROP: Guid = g(0x3a3dcd6c, 0x3eab, 0x43dc, [0xbc, 0xde, 0x45, 0x67, 0x1c, 0xe8, 0x00, 0xc8]);
const IID_DTM: Guid = g(0xa5caee9b, 0x8708, 0x49d1, [0x8d, 0x36, 0x67, 0xd2, 0x5a, 0x8d, 0xa0, 0x0c]);
/// TypedEventHandler<DataTransferManager, DataRequestedEventArgs>
const IID_ON_DATA_REQUESTED: Guid = g(0xec6f9cc8, 0x46d0, 0x5e0e, [0xb4, 0xd2, 0x7d, 0x77, 0x73, 0xae, 0x37, 0xa0]);
const IID_STORAGE_FILE_STATICS: Guid = g(0x5984c710, 0xdaf2, 0x43c8, [0x8b, 0xb4, 0xa4, 0xd3, 0xea, 0xcf, 0xd0, 0x3f]);
const IID_STORAGE_ITEM: Guid = g(0x4207a996, 0xca2f, 0x42f7, [0xbd, 0xe8, 0x8b, 0x10, 0x45, 0x7a, 0x7f, 0x30]);
/// IIterable<IStorageItem>, IIterator<IStorageItem>
const IID_ITEMS_ITERABLE: Guid = g(0xbb8b8418, 0x65d1, 0x544b, [0xb0, 0x83, 0x6d, 0x17, 0x2f, 0x56, 0x8c, 0x73]);
const IID_ITEMS_ITERATOR: Guid = g(0x05b487c2, 0x3830, 0x5d3c, [0x98, 0xda, 0x25, 0xfa, 0x11, 0x54, 0x2d, 0xbd]);
const IID_IUNKNOWN: Guid = g(0x00000000, 0x0000, 0x0000, [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
const IID_INSPECTABLE: Guid = g(0xaf86e2e0, 0xb12d, 0x11ce, [0x96, 0x2a, 0x00, 0x00, 0xcd, 0x29, 0x4e, 0x0e]);
const IID_AGILE: Guid = g(0x94ea2b94, 0xe9cc, 0x49e0, [0xc0, 0xff, 0xee, 0x64, 0xca, 0x8f, 0x5b, 0x90]);

const E_NOINTERFACE: Hresult = 0x8000_4002_u32 as i32;
const E_POINTER: Hresult = 0x8000_4003_u32 as i32;
const E_BOUNDS: Hresult = 0x8000_000B_u32 as i32;
const E_NOTIMPL: Hresult = 0x8000_4001_u32 as i32;

/// What the next DataRequested hands over.
struct Pending {
    text: String,
    title: String,
    items: Vec<Com>,
}

// SAFETY: the StorageItems are agile WinRT objects, held only to be handed to the package
// on the window's thread.
unsafe impl Send for Pending {}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

/// The StorageItems an iterable and its iterators share.
struct AgileItems(Vec<Com>);

// SAFETY: agile WinRT objects (as Pending's), only read -- handed out with a count of their
// own -- by the iterable and its iterators, wherever the share broker calls them.
unsafe impl Send for AgileItems {}
// SAFETY: as above: nothing changes them once made.
unsafe impl Sync for AgileItems {}

impl std::ops::Deref for AgileItems {
    type Target = Vec<Com>;
    fn deref(&self) -> &Vec<Com> {
        &self.0
    }
}
/// The window the handler is on (one DataTransferManager a window, made once).
static HOOKED: AtomicUsize = AtomicUsize::new(0);

/// What went wrong, for the caller's log (rdil-sys logs nothing itself).
fn said(log: &mut Vec<String>, what: &str, hr: Hresult) {
    log.push(format!("{what} failed (0x{:08x})", hr as u32));
}

fn interop() -> Option<Com> {
    factory(CLASS_DTM, &IID_DTM_INTEROP)
}

/// The files, each as a StorageItem (GetFileFromPathAsync, waited for); one that cannot be
/// opened is left out and said in the log.
fn lookup(paths: &[String], log: &mut Vec<String>) -> Vec<Com> {
    let Some(statics) = factory(CLASS_STORAGE_FILE, &IID_STORAGE_FILE_STATICS) else {
        said(log, "StorageFile", -1);
        return Vec::new();
    };
    let mut out = Vec::new();
    for p in paths {
        let h = HString::new(p);
        let mut op: Obj = null_mut();
        // SAFETY: IStorageFileStatics::GetFileFromPathAsync (slot 6): (HSTRING, **op).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void, *mut Obj) -> Hresult>(statics.0, 6)(statics.0, h.0, &mut op) };
        let file = Com::made(hr, op).ok();
        match wait_obj(file, 5000).ok().and_then(|f| query(&f, &IID_STORAGE_ITEM)) {
            Some(item) => out.push(item),
            None => said(log, &format!("the share UI opening {p}"), hr.min(-1)),
        }
    }
    out
}

/// DataRequested: the title, the text, the files.
fn on_data_requested(args: Obj) {
    let Some(args) = borrowed(args) else { return };
    let Some(pending) = PENDING.lock().unwrap_or_else(|p| p.into_inner()).take() else { return };
    // IDataRequestedEventArgs::get_Request (6), IDataRequest::get_Data (6)
    let Some(data) = get_obj(&args, 6).and_then(|r| get_obj(&r, 6)) else { return };
    // IDataPackage::get_Properties (7), IDataPackagePropertySet::put_Title (7)
    if let Some(props) = get_obj(&data, 7) {
        call_str(&props, 7, &pending.title);
    }
    if !pending.text.is_empty() {
        // IDataPackage::SetText (16)
        call_str(&data, 16, &pending.text);
    }
    if !pending.items.is_empty() {
        let it = Iterable::make(pending.items);
        // SAFETY: IDataPackage::SetStorageItems (23): (IIterable<IStorageItem>*, readOnly).
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u8) -> Hresult>(data.0, 23)(data.0, it.0, 1) };
    }
}

/// The share UI for `window` with text and files (absolute paths), either may be empty.
/// False when nothing could be shown; `log` gets what went wrong.
pub fn share(window: crate::win::Hwnd, text: &str, paths: &[String], title: &str, log: &mut Vec<String>) -> bool {
    let hwnd = window.0 as *mut c_void;
    if hwnd.is_null() || (text.is_empty() && paths.is_empty()) {
        return false;
    }
    let items = lookup(paths, log);
    if !paths.is_empty() && items.is_empty() && text.is_empty() {
        return false;
    }
    *PENDING.lock().unwrap_or_else(|p| p.into_inner()) = Some(Pending { text: text.to_string(), title: if title.is_empty() { "Share".to_string() } else { title.to_string() }, items });
    let Some(interop) = interop() else {
        said(log, "DataTransferManager", -1);
        return false;
    };
    if HOOKED.load(Ordering::Relaxed) != hwnd as usize {
        let mut dtm: Obj = null_mut();
        // SAFETY: IDataTransferManagerInterop::GetForWindow (slot 3): (HWND, REFIID, void**).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void, *const Guid, *mut Obj) -> Hresult>(interop.0, 3)(interop.0, hwnd, &IID_DTM, &mut dtm) };
        let Ok(dtm) = Com::made(hr, dtm) else {
            said(log, "DataTransferManager for the window", hr);
            return false;
        };
        let f: Handler = Box::new(|_, args| on_data_requested(args));
        if subscribe(&dtm, 6, IID_ON_DATA_REQUESTED, f).is_none() {
            said(log, "DataRequested", -1);
            return false;
        }
        // (the manager lives with the window; the handler with it)
        std::mem::forget(dtm);
        HOOKED.store(hwnd as usize, Ordering::Relaxed);
    }
    // SAFETY: IDataTransferManagerInterop::ShowShareUIForWindow (slot 4): (HWND).
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void) -> Hresult>(interop.0, 4)(interop.0, hwnd) };
    if hr < 0 {
        said(log, "ShowShareUIForWindow", hr);
        return false;
    }
    true
}

// ---- IIterable<IStorageItem> over a list: SetStorageItems wants an iterable, and the SDK
// offers no way to make one but to write one (DIL's ItemIterable) ----

#[repr(C)]
struct Iterable {
    vtbl: *const IterableVtbl,
    refs: AtomicU32,
    items: std::sync::Arc<AgileItems>,
}

#[repr(C)]
struct IterableVtbl {
    query: unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(Obj) -> u32,
    release: unsafe extern "system" fn(Obj) -> u32,
    get_iids: unsafe extern "system" fn(Obj, *mut u32, *mut *mut Guid) -> Hresult,
    class_name: unsafe extern "system" fn(Obj, *mut *mut c_void) -> Hresult,
    trust: unsafe extern "system" fn(Obj, *mut i32) -> Hresult,
    first: unsafe extern "system" fn(Obj, *mut Obj) -> Hresult,
}

#[repr(C)]
struct Iterator {
    vtbl: *const IteratorVtbl,
    refs: AtomicU32,
    items: std::sync::Arc<AgileItems>,
    at: AtomicUsize,
}

#[repr(C)]
struct IteratorVtbl {
    query: unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(Obj) -> u32,
    release: unsafe extern "system" fn(Obj) -> u32,
    get_iids: unsafe extern "system" fn(Obj, *mut u32, *mut *mut Guid) -> Hresult,
    class_name: unsafe extern "system" fn(Obj, *mut *mut c_void) -> Hresult,
    trust: unsafe extern "system" fn(Obj, *mut i32) -> Hresult,
    current: unsafe extern "system" fn(Obj, *mut Obj) -> Hresult,
    has_current: unsafe extern "system" fn(Obj, *mut u8) -> Hresult,
    move_next: unsafe extern "system" fn(Obj, *mut u8) -> Hresult,
    get_many: unsafe extern "system" fn(Obj, u32, *mut Obj, *mut u32) -> Hresult,
}

static ITERABLE_VTBL: IterableVtbl = IterableVtbl { query: it_query::<Iterable>, add_ref: it_add_ref::<Iterable>, release: it_release::<Iterable>, get_iids, class_name, trust, first };
static ITERATOR_VTBL: IteratorVtbl = IteratorVtbl { query: it_query::<Iterator>, add_ref: it_add_ref::<Iterator>, release: it_release::<Iterator>, get_iids, class_name, trust, current, has_current, move_next, get_many };

/// What both objects share: a count and the interface they are.
trait Counted {
    fn refs(&self) -> &AtomicU32;
    const IID: Guid;
}

impl Counted for Iterable {
    fn refs(&self) -> &AtomicU32 {
        &self.refs
    }
    const IID: Guid = IID_ITEMS_ITERABLE;
}

impl Counted for Iterator {
    fn refs(&self) -> &AtomicU32 {
        &self.refs
    }
    const IID: Guid = IID_ITEMS_ITERATOR;
}

impl Iterable {
    fn make(items: Vec<Com>) -> Com {
        Com(Box::into_raw(Box::new(Iterable { vtbl: &ITERABLE_VTBL, refs: AtomicU32::new(1), items: std::sync::Arc::new(AgileItems(items)) })) as Obj)
    }
}

unsafe extern "system" fn it_query<T: Counted>(this: Obj, iid: *const Guid, out: *mut Obj) -> Hresult {
    // SAFETY: `this` is a T; `iid` and `out` the caller's.
    unsafe {
        if out.is_null() {
            return E_POINTER;
        }
        let want = *iid;
        if want == IID_IUNKNOWN || want == IID_INSPECTABLE || want == T::IID || want == IID_AGILE {
            (*(this as *const T)).refs().fetch_add(1, Ordering::Relaxed);
            *out = this;
            return 0;
        }
        *out = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn it_add_ref<T: Counted>(this: Obj) -> u32 {
    // SAFETY: a live T.
    unsafe { (*(this as *const T)).refs().fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn it_release<T: Counted>(this: Obj) -> u32 {
    // SAFETY: a live T made by Box::into_raw; freed at the last count.
    unsafe {
        let left = (*(this as *const T)).refs().fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this as *mut T));
        }
        left
    }
}

unsafe extern "system" fn get_iids(_: Obj, n: *mut u32, out: *mut *mut Guid) -> Hresult {
    // SAFETY: the caller's out-parameters; no interfaces listed (allowed).
    unsafe {
        *n = 0;
        *out = null_mut();
    }
    0
}

unsafe extern "system" fn class_name(_: Obj, out: *mut *mut c_void) -> Hresult {
    // SAFETY: the caller's out-parameter: a null HSTRING is the empty name.
    unsafe { *out = null_mut() };
    E_NOTIMPL
}

unsafe extern "system" fn trust(_: Obj, out: *mut i32) -> Hresult {
    // SAFETY: the caller's out-parameter; BaseTrust is 0.
    unsafe { *out = 0 };
    0
}

unsafe extern "system" fn first(this: Obj, out: *mut Obj) -> Hresult {
    // SAFETY: a live Iterable; `out` the caller's.
    unsafe {
        let me = &*(this as *const Iterable);
        let it = Box::new(Iterator { vtbl: &ITERATOR_VTBL, refs: AtomicU32::new(1), items: me.items.clone(), at: AtomicUsize::new(0) });
        *out = Box::into_raw(it) as Obj;
    }
    0
}

fn give(c: &Com) -> Obj {
    // SAFETY: AddRef (slot 1) for the reference handed out.
    unsafe { slot::<unsafe extern "system" fn(Obj) -> u32>(c.0, 1)(c.0) };
    c.0
}

unsafe extern "system" fn current(this: Obj, out: *mut Obj) -> Hresult {
    // SAFETY: a live Iterator; `out` the caller's.
    unsafe {
        let me = &*(this as *const Iterator);
        match me.items.get(me.at.load(Ordering::Relaxed)) {
            Some(c) => {
                *out = give(c);
                0
            }
            None => E_BOUNDS,
        }
    }
}

unsafe extern "system" fn has_current(this: Obj, out: *mut u8) -> Hresult {
    // SAFETY: as above.
    unsafe {
        let me = &*(this as *const Iterator);
        *out = u8::from(me.at.load(Ordering::Relaxed) < me.items.len());
    }
    0
}

unsafe extern "system" fn move_next(this: Obj, out: *mut u8) -> Hresult {
    // SAFETY: as above.
    unsafe {
        let me = &*(this as *const Iterator);
        let at = me.at.load(Ordering::Relaxed);
        let next = if at < me.items.len() { at + 1 } else { at };
        me.at.store(next, Ordering::Relaxed);
        *out = u8::from(next < me.items.len());
    }
    0
}

unsafe extern "system" fn get_many(this: Obj, capacity: u32, items: *mut Obj, actual: *mut u32) -> Hresult {
    // SAFETY: as above; `items` holds `capacity` slots.
    unsafe {
        let me = &*(this as *const Iterator);
        let mut n = 0u32;
        while n < capacity {
            let at = me.at.load(Ordering::Relaxed);
            let Some(c) = me.items.get(at) else { break };
            *items.add(n as usize) = give(c);
            me.at.store(at + 1, Ordering::Relaxed);
            n += 1;
        }
        *actual = n;
    }
    0
}
