//! UI Automation providers for a window (DIL's dil_win32_uia.cpp): what Narrator, Inspect
//! and any UIA client see.
//!
//! UIA calls a provider from threads of its own; the tree belongs to the frame thread. So
//! the providers serve from a [`Snapshot`] the frame thread publishes after each build,
//! and an action a client asks for (Invoke, Toggle, Select, Expand) is queued for the
//! frame thread to perform as a tap at the node's centre. Nothing here touches the tree.
//!
//! The providers are COM servers written by hand (DECISIONS D68, UNSAFE_LEDGER #8): one
//! `#[repr(C)]` object a provider, with one vtable pointer per interface it implements,
//! laid out as a C++ class with several bases is; a method finds its object from the
//! interface pointer it is called on by the field's offset. Each object counts its
//! references atomically (UIA calls from any thread) and holds the window's shared state
//! by `Arc`.

use crate::com::{Guid, Hresult, slot};
use crate::win::Hwnd;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

type Obj = *mut c_void;

const S_OK: Hresult = 0;
const E_NOINTERFACE: Hresult = 0x8000_4002_u32 as i32;
const E_OUTOFMEMORY: Hresult = 0x8007_000E_u32 as i32;
const UIA_E_ELEMENTNOTENABLED: Hresult = 0x8004_0200_u32 as i32;
const UIA_E_ELEMENTNOTAVAILABLE: Hresult = 0x8004_0201_u32 as i32;
const UIA_E_NOTSUPPORTED: Hresult = 0x8004_0204_u32 as i32;

pub const ROOT_OBJECT_ID: isize = -25;

// control types
pub const CT_BUTTON: i32 = 50000;
pub const CT_CHECKBOX: i32 = 50002;
pub const CT_COMBOBOX: i32 = 50003;
pub const CT_EDIT: i32 = 50004;
pub const CT_HYPERLINK: i32 = 50005;
pub const CT_IMAGE: i32 = 50006;
pub const CT_LISTITEM: i32 = 50007;
pub const CT_LIST: i32 = 50008;
pub const CT_MENUITEM: i32 = 50011;
pub const CT_TABITEM: i32 = 50019;
pub const CT_PANE: i32 = 50033;
pub const CT_PROGRESSBAR: i32 = 50012;
pub const CT_RADIOBUTTON: i32 = 50013;
pub const CT_SLIDER: i32 = 50015;
pub const CT_TEXT: i32 = 50020;
pub const CT_GROUP: i32 = 50026;
pub const CT_WINDOW: i32 = 50032;
pub const CT_HEADER: i32 = 50034;

// properties
const P_CONTROL_TYPE: i32 = 30003;
const P_LOCALIZED_CONTROL_TYPE: i32 = 30004;
const P_NAME: i32 = 30005;
const P_HAS_KEYBOARD_FOCUS: i32 = 30008;
const P_IS_KEYBOARD_FOCUSABLE: i32 = 30009;
const P_IS_ENABLED: i32 = 30010;
const P_AUTOMATION_ID: i32 = 30011;
const P_HELP_TEXT: i32 = 30013;
const P_IS_CONTROL_ELEMENT: i32 = 30016;
const P_IS_CONTENT_ELEMENT: i32 = 30017;
const P_NATIVE_WINDOW_HANDLE: i32 = 30020;
const P_IS_OFFSCREEN: i32 = 30022;
const P_FRAMEWORK_ID: i32 = 30024;
const P_VALUE_VALUE: i32 = 30045;
const P_VALUE_IS_READ_ONLY: i32 = 30046;
const P_EXPAND_COLLAPSE_STATE: i32 = 30070;
const P_TOGGLE_STATE: i32 = 30086;
// patterns
const PAT_INVOKE: i32 = 10000;
const PAT_VALUE: i32 = 10002;
const PAT_EXPAND_COLLAPSE: i32 = 10005;
const PAT_SELECTION_ITEM: i32 = 10010;
const PAT_TOGGLE: i32 = 10015;
// events
const EV_FOCUS_CHANGED: i32 = 20005;

const VT_I4: u16 = 3;
const VT_BSTR: u16 = 8;
const VT_BOOL: u16 = 11;

const IID_IUNKNOWN: Guid = Guid(0x0000_0000, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_SIMPLE: Guid = Guid(0xD6DD_68D1, 0x86FD, 0x4332, [0x86, 0x66, 0x9A, 0xBE, 0xDE, 0xA2, 0xD2, 0x4C]);
const IID_FRAGMENT: Guid = Guid(0xF706_3DA8, 0x8359, 0x439C, [0x92, 0x97, 0xBB, 0xC5, 0x29, 0x9A, 0x7D, 0x87]);
const IID_FRAGMENT_ROOT: Guid = Guid(0x620C_E2A5, 0xAB8F, 0x40A9, [0x86, 0xCB, 0xDE, 0x3C, 0x75, 0x59, 0x9B, 0x58]);
const IID_INVOKE: Guid = Guid(0x54FC_B24B, 0xE18E, 0x47A2, [0xB4, 0xD3, 0xEC, 0xCB, 0xE7, 0x75, 0x99, 0xA2]);
const IID_TOGGLE: Guid = Guid(0x56D0_0BD0, 0xC4F4, 0x433C, [0xA8, 0x36, 0x1A, 0x52, 0xA5, 0x7E, 0x08, 0x92]);
const IID_SELECTION_ITEM: Guid = Guid(0x2ACA_D808, 0xB2D4, 0x452D, [0xA4, 0x07, 0x91, 0xFF, 0x1A, 0xD1, 0x67, 0xB2]);
const IID_VALUE: Guid = Guid(0xC793_5180, 0x6FB3, 0x4201, [0xB1, 0x74, 0x7D, 0xF7, 0x3A, 0xDB, 0xF6, 0x4A]);
const IID_EXPAND_COLLAPSE: Guid = Guid(0xD847_D3A5, 0xCAB0, 0x4A98, [0x8C, 0x32, 0xEC, 0xB4, 0x5C, 0x59, 0xAD, 0x24]);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Variant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    val: u64,
    extra: u64,
}

impl Variant {
    const EMPTY: Variant = Variant { vt: 0, r1: 0, r2: 0, r3: 0, val: 0, extra: 0 };
    fn int(v: i32) -> Variant {
        Variant { vt: VT_I4, val: v as u32 as u64, ..Variant::EMPTY }
    }
    fn bool(b: bool) -> Variant {
        Variant { vt: VT_BOOL, val: if b { 0xFFFF } else { 0 }, ..Variant::EMPTY }
    }
    fn str(s: &str) -> Variant {
        Variant { vt: VT_BSTR, val: bstr(s) as usize as u64, ..Variant::EMPTY }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct UiaRect {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocStringLen(s: *const u16, n: u32) -> *mut u16;
    fn SysFreeString(s: *mut u16);
    fn SafeArrayCreateVector(vt: u16, lower: i32, n: u32) -> *mut c_void;
    fn SafeArrayPutElement(sa: *mut c_void, index: *const i32, v: *const c_void) -> Hresult;
    fn VariantClear(v: *mut Variant) -> Hresult;
}

#[link(name = "uiautomationcore")]
unsafe extern "system" {
    fn UiaReturnRawElementProvider(h: *mut c_void, wp: usize, lp: isize, el: Obj) -> isize;
    fn UiaHostProviderFromHwnd(h: *mut c_void, out: *mut Obj) -> Hresult;
    fn UiaRaiseStructureChangedEvent(el: Obj, kind: i32, id: *mut i32, n: i32) -> Hresult;
    fn UiaRaiseAutomationPropertyChangedEvent(el: Obj, id: i32, old: Variant, new: Variant) -> Hresult;
    fn UiaRaiseAutomationEvent(el: Obj, id: i32) -> Hresult;
    fn UiaClientsAreListening() -> i32;
    fn UiaDisconnectProvider(el: Obj) -> Hresult;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn ClientToScreen(h: *mut c_void, p: *mut crate::win::Point) -> i32;
    fn GetClientRect(h: *mut c_void, r: *mut crate::win::Rect) -> i32;
    fn PostMessageW(h: *mut c_void, m: u32, w: usize, l: isize) -> i32;
}

fn bstr(s: &str) -> *mut u16 {
    let w: Vec<u16> = s.encode_utf16().collect();
    // SAFETY: a buffer of the length said; the BSTR is the caller's (or the VARIANT's).
    unsafe { SysAllocStringLen(w.as_ptr(), w.len() as u32) }
}

/// One node as the providers report it: the host's tree turned into what UIA asks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    /// -1: a top node
    pub parent: i32,
    pub children: Vec<i32>,
    pub control_type: i32,
    pub localized_type: String,
    pub name: String,
    /// UIA_HelpText; empty: none
    pub help: String,
    /// the Value pattern's value; None: no Value pattern
    pub value: Option<String>,
    pub read_only: bool,
    /// the Toggle pattern's state; None: no Toggle pattern
    pub toggle: Option<bool>,
    /// a radio button: SelectionItem, selected
    pub radio: Option<bool>,
    /// a combo box: ExpandCollapse, expanded
    pub combo: Option<bool>,
    /// Invoke
    pub invoke: bool,
    pub enabled: bool,
    pub focusable: bool,
    pub focused: bool,
    /// a slider: a SetFocus gives it the keyboard
    pub adjustable: bool,
    /// client px
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// the item it stands for, for the host
    pub item: u64,
}

/// What the providers of one window serve from, and what clients asked of it.
#[derive(Default)]
struct Shared {
    nodes: Vec<Node>,
    /// each node's element id: what a provider is bound to
    ids: Vec<i32>,
    top: Vec<i32>,
    focused: i32,
    hwnd: isize,
    title: String,
    /// taps clients asked for, client px
    taps: Vec<(f32, f32)>,
    /// sliders a client moved to: given the keyboard on the frame thread
    focus_items: Vec<u64>,
}

/// One window UIA describes. Shared with every provider of it; a closed window's is left
/// dead (hwnd 0, empty) so a provider a client still holds never dangles.
pub struct Win {
    s: Mutex<Shared>,
    asked: AtomicBool,
    root: Mutex<Obj>,
}

// SAFETY: (UNSAFE_LEDGER #8) `root` is a COM pointer to our own RootProv, whose count is
// atomic and whose state is behind the Arc<Win> it holds; it is only used under the
// Mutex, and only to AddRef/QueryInterface/Release, which our provider does thread-safely.
unsafe impl Send for Win {}
// SAFETY: as above.
unsafe impl Sync for Win {}

fn lock(w: &Win) -> std::sync::MutexGuard<'_, Shared> {
    w.s.lock().unwrap_or_else(|p| p.into_inner())
}

/// Where the element `id` is now (the index `hint` first), or None when it is gone.
fn at(s: &Shared, hint: &AtomicI32, id: i32) -> Option<usize> {
    let h = hint.load(Ordering::Relaxed);
    if h >= 0 && (h as usize) < s.ids.len() && s.ids[h as usize] == id {
        return Some(h as usize);
    }
    let i = s.ids.iter().position(|&x| x == id)?;
    hint.store(i as i32, Ordering::Relaxed);
    Some(i)
}

fn post_null(hwnd: isize) {
    if hwnd != 0 {
        // SAFETY: a value message to a window handle (a stale one refuses it).
        unsafe { PostMessageW(hwnd as *mut c_void, 0, 0, 0) };
    }
}

fn client_origin(hwnd: isize) -> Option<(f64, f64)> {
    let mut p = crate::win::Point::default();
    // SAFETY: a POINT to convert.
    (hwnd != 0 && unsafe { ClientToScreen(hwnd as *mut c_void, &mut p) } != 0).then_some((p.x as f64, p.y as f64))
}

fn same(a: &Guid, b: *const Guid) -> bool {
    // SAFETY: the system hands a valid IID pointer to QueryInterface.
    !b.is_null() && unsafe { *b == *a }
}

// ---- the window's root provider: Simple + Fragment + FragmentRoot ----

#[repr(C)]
struct SimpleVtbl<T> {
    qi: unsafe extern "system" fn(*mut T, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut T) -> u32,
    release: unsafe extern "system" fn(*mut T) -> u32,
    get_options: unsafe extern "system" fn(*mut T, *mut i32) -> Hresult,
    get_pattern: unsafe extern "system" fn(*mut T, i32, *mut Obj) -> Hresult,
    get_property: unsafe extern "system" fn(*mut T, i32, *mut Variant) -> Hresult,
    get_host: unsafe extern "system" fn(*mut T, *mut Obj) -> Hresult,
}

#[repr(C)]
struct FragmentVtbl<T> {
    qi: unsafe extern "system" fn(*mut T, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut T) -> u32,
    release: unsafe extern "system" fn(*mut T) -> u32,
    navigate: unsafe extern "system" fn(*mut T, i32, *mut Obj) -> Hresult,
    get_runtime_id: unsafe extern "system" fn(*mut T, *mut *mut c_void) -> Hresult,
    get_bounds: unsafe extern "system" fn(*mut T, *mut UiaRect) -> Hresult,
    get_embedded: unsafe extern "system" fn(*mut T, *mut *mut c_void) -> Hresult,
    set_focus: unsafe extern "system" fn(*mut T) -> Hresult,
    get_root: unsafe extern "system" fn(*mut T, *mut Obj) -> Hresult,
}

#[repr(C)]
struct RootVtbl<T> {
    qi: unsafe extern "system" fn(*mut T, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut T) -> u32,
    release: unsafe extern "system" fn(*mut T) -> u32,
    from_point: unsafe extern "system" fn(*mut T, f64, f64, *mut Obj) -> Hresult,
    get_focus: unsafe extern "system" fn(*mut T, *mut Obj) -> Hresult,
}

/// The pointer to the interface whose vtable field is at `off`, on the object at `base`.
fn iface<B>(base: *mut B, off: usize) -> Obj {
    (base as *mut u8).wrapping_add(off) as Obj
}

/// The object an interface pointer belongs to, from the vtable field's offset.
///
/// # Safety
/// `this` is a pointer to the field at `off` of a live `B`.
unsafe fn base_of<B>(this: *mut c_void, off: usize) -> *mut B {
    (this as *mut u8).wrapping_sub(off) as *mut B
}

#[repr(C)]
struct RootProv {
    v_simple: *const SimpleVtbl<c_void>,
    v_fragment: *const FragmentVtbl<c_void>,
    v_root: *const RootVtbl<c_void>,
    refs: AtomicU32,
    win: Arc<Win>,
}

const R_SIMPLE: usize = offset_of!(RootProv, v_simple);
const R_FRAGMENT: usize = offset_of!(RootProv, v_fragment);
const R_ROOT: usize = offset_of!(RootProv, v_root);

macro_rules! unknown_methods {
    ($qi:ident, $add:ident, $rel:ident, $ty:ty, $off:expr, $query:ident) => {
        unsafe extern "system" fn $qi(this: *mut c_void, iid: *const Guid, out: *mut Obj) -> Hresult {
            // SAFETY: `this` is the interface field at $off of a live object.
            unsafe { $query(base_of::<$ty>(this, $off), iid, out) }
        }
        unsafe extern "system" fn $add(this: *mut c_void) -> u32 {
            // SAFETY: as above.
            unsafe { (*base_of::<$ty>(this, $off)).refs.fetch_add(1, Ordering::AcqRel) + 1 }
        }
        unsafe extern "system" fn $rel(this: *mut c_void) -> u32 {
            // SAFETY: as above; at 0 the object goes back into its Box, once.
            unsafe {
                let b = base_of::<$ty>(this, $off);
                let r = (*b).refs.fetch_sub(1, Ordering::AcqRel) - 1;
                if r == 0 {
                    drop(Box::from_raw(b));
                }
                r
            }
        }
    };
}

/// QueryInterface on a RootProv.
///
/// # Safety
/// `b` is a live RootProv; `out` the caller's.
unsafe fn root_query(b: *mut RootProv, iid: *const Guid, out: *mut Obj) -> Hresult {
    let p = if same(&IID_IUNKNOWN, iid) || same(&IID_SIMPLE, iid) {
        iface(b, R_SIMPLE)
    } else if same(&IID_FRAGMENT, iid) {
        iface(b, R_FRAGMENT)
    } else if same(&IID_FRAGMENT_ROOT, iid) {
        iface(b, R_ROOT)
    } else {
        // SAFETY: the caller's out pointer.
        unsafe { *out = null_mut() };
        return E_NOINTERFACE;
    };
    // SAFETY: a live RootProv; the caller's out pointer.
    unsafe {
        (*b).refs.fetch_add(1, Ordering::AcqRel);
        *out = p;
    }
    S_OK
}

unknown_methods!(rs_qi, rs_add, rs_rel, RootProv, R_SIMPLE, root_query);
unknown_methods!(rf_qi, rf_add, rf_rel, RootProv, R_FRAGMENT, root_query);
unknown_methods!(rr_qi, rr_add, rr_rel, RootProv, R_ROOT, root_query);

/// The object behind one of RootProv's interface pointers, for a method's body.
///
/// # Safety
/// `this` is the field at `off` of a live RootProv, which outlives the reference.
unsafe fn root<'a>(this: *mut c_void, off: usize) -> &'a RootProv {
    // SAFETY: the caller's word.
    unsafe { &*base_of::<RootProv>(this, off) }
}

unsafe extern "system" fn rs_options(_: *mut c_void, o: *mut i32) -> Hresult {
    // SAFETY: the caller's out pointer. ServerSideProvider | UseComThreading.
    unsafe { *o = 0x2 | 0x20 };
    S_OK
}

unsafe extern "system" fn rs_pattern(_: *mut c_void, _: i32, p: *mut Obj) -> Hresult {
    // SAFETY: the caller's out pointer.
    unsafe { *p = null_mut() };
    S_OK
}

unsafe extern "system" fn rs_property(this: *mut c_void, id: i32, v: *mut Variant) -> Hresult {
    // SAFETY: an interface of a live RootProv; the caller's VARIANT.
    unsafe {
        *v = Variant::EMPTY;
        let s = lock(&root(this, R_SIMPLE).win);
        *v = match id {
            P_CONTROL_TYPE => Variant::int(CT_WINDOW),
            P_NAME => Variant::str(&s.title),
            P_FRAMEWORK_ID => Variant::str("DIL"),
            P_IS_CONTROL_ELEMENT | P_IS_CONTENT_ELEMENT | P_IS_ENABLED => Variant::bool(true),
            P_NATIVE_WINDOW_HANDLE => Variant::int(s.hwnd as i32),
            _ => Variant::EMPTY,
        };
    }
    S_OK
}

unsafe extern "system" fn rs_host(this: *mut c_void, p: *mut Obj) -> Hresult {
    // SAFETY: an interface of a live RootProv; the caller's out pointer.
    unsafe {
        let hwnd = lock(&root(this, R_SIMPLE).win).hwnd;
        if hwnd == 0 {
            *p = null_mut();
            return UIA_E_ELEMENTNOTAVAILABLE;
        }
        UiaHostProviderFromHwnd(hwnd as *mut c_void, p)
    }
}

unsafe extern "system" fn rf_navigate(this: *mut c_void, dir: i32, out: *mut Obj) -> Hresult {
    // SAFETY: an interface of a live RootProv; the caller's out pointer.
    unsafe {
        *out = null_mut();
        let w = &root(this, R_FRAGMENT).win;
        let s = lock(w);
        let pick = match dir {
            3 => s.top.first().copied(),
            4 => s.top.last().copied(),
            _ => None,
        };
        if let Some(i) = pick {
            *out = node_provider(w, &s, i);
        }
    }
    S_OK
}

unsafe extern "system" fn rf_runtime_id(_: *mut c_void, id: *mut *mut c_void) -> Hresult {
    // SAFETY: the caller's out pointer; the host window supplies the root's.
    unsafe { *id = null_mut() };
    S_OK
}

unsafe extern "system" fn rf_bounds(this: *mut c_void, r: *mut UiaRect) -> Hresult {
    // SAFETY: an interface of a live RootProv; the caller's UiaRect.
    unsafe {
        let hwnd = lock(&root(this, R_FRAGMENT).win).hwnd;
        let mut rc = crate::win::Rect::default();
        let Some((x, y)) = client_origin(hwnd) else { return UIA_E_ELEMENTNOTAVAILABLE };
        if GetClientRect(hwnd as *mut c_void, &mut rc) == 0 {
            return UIA_E_ELEMENTNOTAVAILABLE;
        }
        *r = UiaRect { left: x, top: y, width: rc.width() as f64, height: rc.height() as f64 };
    }
    S_OK
}

unsafe extern "system" fn rf_embedded(_: *mut c_void, roots: *mut *mut c_void) -> Hresult {
    // SAFETY: the caller's out pointer.
    unsafe { *roots = null_mut() };
    S_OK
}

unsafe extern "system" fn rf_set_focus(_: *mut c_void) -> Hresult {
    S_OK
}

unsafe extern "system" fn rf_root(this: *mut c_void, out: *mut Obj) -> Hresult {
    // SAFETY: an interface of a live RootProv.
    unsafe { root_query(base_of::<RootProv>(this, R_FRAGMENT), &IID_FRAGMENT_ROOT, out) }
}

unsafe extern "system" fn rr_from_point(this: *mut c_void, x: f64, y: f64, out: *mut Obj) -> Hresult {
    // SAFETY: an interface of a live RootProv; the caller's out pointer.
    unsafe {
        *out = null_mut();
        let w = &root(this, R_ROOT).win;
        let s = lock(w);
        let Some((ox, oy)) = client_origin(s.hwnd) else { return S_OK };
        let (cx, cy) = ((x - ox) as f32, (y - oy) as f32);
        // the deepest node holding the point: parents come before children, the last wins
        let best = s.nodes.iter().rposition(|n| cx >= n.x && cx < n.x + n.w && cy >= n.y && cy < n.y + n.h);
        if let Some(i) = best {
            *out = node_provider(w, &s, i as i32);
        }
    }
    S_OK
}

unsafe extern "system" fn rr_focus(this: *mut c_void, out: *mut Obj) -> Hresult {
    // SAFETY: an interface of a live RootProv; the caller's out pointer.
    unsafe {
        *out = null_mut();
        let w = &root(this, R_ROOT).win;
        let s = lock(w);
        if s.focused >= 0 {
            *out = node_provider(w, &s, s.focused);
        }
    }
    S_OK
}

static ROOT_SIMPLE: SimpleVtbl<c_void> = SimpleVtbl { qi: rs_qi, add_ref: rs_add, release: rs_rel, get_options: rs_options, get_pattern: rs_pattern, get_property: rs_property, get_host: rs_host };
static ROOT_FRAGMENT: FragmentVtbl<c_void> = FragmentVtbl { qi: rf_qi, add_ref: rf_add, release: rf_rel, navigate: rf_navigate, get_runtime_id: rf_runtime_id, get_bounds: rf_bounds, get_embedded: rf_embedded, set_focus: rf_set_focus, get_root: rf_root };
static ROOT_ROOT: RootVtbl<c_void> = RootVtbl { qi: rr_qi, add_ref: rr_add, release: rr_rel, from_point: rr_from_point, get_focus: rr_focus };

// ---- one node's provider ----

#[repr(C)]
struct OneVtbl<T> {
    qi: unsafe extern "system" fn(*mut T, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut T) -> u32,
    release: unsafe extern "system" fn(*mut T) -> u32,
    call: unsafe extern "system" fn(*mut T) -> Hresult,
}

#[repr(C)]
struct ToggleVtbl<T> {
    qi: unsafe extern "system" fn(*mut T, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut T) -> u32,
    release: unsafe extern "system" fn(*mut T) -> u32,
    toggle: unsafe extern "system" fn(*mut T) -> Hresult,
    get_state: unsafe extern "system" fn(*mut T, *mut i32) -> Hresult,
}

#[repr(C)]
struct SelVtbl<T> {
    qi: unsafe extern "system" fn(*mut T, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut T) -> u32,
    release: unsafe extern "system" fn(*mut T) -> u32,
    select: unsafe extern "system" fn(*mut T) -> Hresult,
    add: unsafe extern "system" fn(*mut T) -> Hresult,
    remove: unsafe extern "system" fn(*mut T) -> Hresult,
    is_selected: unsafe extern "system" fn(*mut T, *mut i32) -> Hresult,
    container: unsafe extern "system" fn(*mut T, *mut Obj) -> Hresult,
}

#[repr(C)]
struct ValueVtbl<T> {
    qi: unsafe extern "system" fn(*mut T, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut T) -> u32,
    release: unsafe extern "system" fn(*mut T) -> u32,
    set_value: unsafe extern "system" fn(*mut T, *const u16) -> Hresult,
    get_value: unsafe extern "system" fn(*mut T, *mut *mut u16) -> Hresult,
    read_only: unsafe extern "system" fn(*mut T, *mut i32) -> Hresult,
}

#[repr(C)]
struct ExpandVtbl<T> {
    qi: unsafe extern "system" fn(*mut T, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut T) -> u32,
    release: unsafe extern "system" fn(*mut T) -> u32,
    expand: unsafe extern "system" fn(*mut T) -> Hresult,
    collapse: unsafe extern "system" fn(*mut T) -> Hresult,
    get_state: unsafe extern "system" fn(*mut T, *mut i32) -> Hresult,
}

#[repr(C)]
struct NodeProv {
    v_simple: *const SimpleVtbl<c_void>,
    v_fragment: *const FragmentVtbl<c_void>,
    v_invoke: *const OneVtbl<c_void>,
    v_toggle: *const ToggleVtbl<c_void>,
    v_sel: *const SelVtbl<c_void>,
    v_value: *const ValueVtbl<c_void>,
    v_expand: *const ExpandVtbl<c_void>,
    refs: AtomicU32,
    win: Arc<Win>,
    hint: AtomicI32,
    id: i32,
}

const N_SIMPLE: usize = offset_of!(NodeProv, v_simple);
const N_FRAGMENT: usize = offset_of!(NodeProv, v_fragment);
const N_INVOKE: usize = offset_of!(NodeProv, v_invoke);
const N_TOGGLE: usize = offset_of!(NodeProv, v_toggle);
const N_SEL: usize = offset_of!(NodeProv, v_sel);
const N_VALUE: usize = offset_of!(NodeProv, v_value);
const N_EXPAND: usize = offset_of!(NodeProv, v_expand);

/// QueryInterface on a NodeProv.
///
/// # Safety
/// `b` is a live NodeProv; `out` the caller's.
unsafe fn node_query(b: *mut NodeProv, iid: *const Guid, out: *mut Obj) -> Hresult {
    let off = if same(&IID_IUNKNOWN, iid) || same(&IID_SIMPLE, iid) {
        N_SIMPLE
    } else if same(&IID_FRAGMENT, iid) {
        N_FRAGMENT
    } else if same(&IID_INVOKE, iid) {
        N_INVOKE
    } else if same(&IID_TOGGLE, iid) {
        N_TOGGLE
    } else if same(&IID_SELECTION_ITEM, iid) {
        N_SEL
    } else if same(&IID_VALUE, iid) {
        N_VALUE
    } else if same(&IID_EXPAND_COLLAPSE, iid) {
        N_EXPAND
    } else {
        // SAFETY: the caller's out pointer.
        unsafe { *out = null_mut() };
        return E_NOINTERFACE;
    };
    // SAFETY: a live NodeProv; the caller's out pointer.
    unsafe {
        (*b).refs.fetch_add(1, Ordering::AcqRel);
        *out = iface(b, off);
    }
    S_OK
}

unknown_methods!(ns_qi, ns_add, ns_rel, NodeProv, N_SIMPLE, node_query);
unknown_methods!(nf_qi, nf_add, nf_rel, NodeProv, N_FRAGMENT, node_query);
unknown_methods!(ni_qi, ni_add, ni_rel, NodeProv, N_INVOKE, node_query);
unknown_methods!(nt_qi, nt_add, nt_rel, NodeProv, N_TOGGLE, node_query);
unknown_methods!(nl_qi, nl_add, nl_rel, NodeProv, N_SEL, node_query);
unknown_methods!(nv_qi, nv_add, nv_rel, NodeProv, N_VALUE, node_query);
unknown_methods!(ne_qi, ne_add, ne_rel, NodeProv, N_EXPAND, node_query);

/// The object behind one of NodeProv's interface pointers.
///
/// # Safety
/// `this` is the field at `off` of a live NodeProv, which outlives the reference.
unsafe fn node<'a>(this: *mut c_void, off: usize) -> &'a NodeProv {
    // SAFETY: the caller's word.
    unsafe { &*base_of::<NodeProv>(this, off) }
}

/// The node's index now, under the lock, with the shared state.
fn with_node<R>(n: &NodeProv, f: impl FnOnce(&mut Shared, usize) -> R) -> Result<R, Hresult> {
    let mut s = lock(&n.win);
    let Some(i) = at(&s, &n.hint, n.id) else { return Err(UIA_E_ELEMENTNOTAVAILABLE) };
    Ok(f(&mut s, i))
}

unsafe extern "system" fn ns_pattern(this: *mut c_void, id: i32, p: *mut Obj) -> Hresult {
    // SAFETY: an interface of a live NodeProv; the caller's out pointer.
    unsafe {
        *p = null_mut();
        let n = node(this, N_SIMPLE);
        let off = match with_node(n, |s, i| {
            let nd = &s.nodes[i];
            match id {
                PAT_INVOKE if nd.invoke => Some(N_INVOKE),
                PAT_TOGGLE if nd.toggle.is_some() => Some(N_TOGGLE),
                PAT_SELECTION_ITEM if nd.radio.is_some() => Some(N_SEL),
                PAT_VALUE if nd.value.is_some() => Some(N_VALUE),
                PAT_EXPAND_COLLAPSE if nd.combo.is_some() => Some(N_EXPAND),
                _ => None,
            }
        }) {
            Ok(o) => o,
            Err(hr) => return hr,
        };
        if let Some(off) = off {
            let b = base_of::<NodeProv>(this, N_SIMPLE);
            (*b).refs.fetch_add(1, Ordering::AcqRel);
            *p = iface(b, off);
        }
    }
    S_OK
}

unsafe extern "system" fn ns_property(this: *mut c_void, id: i32, v: *mut Variant) -> Hresult {
    // SAFETY: an interface of a live NodeProv; the caller's VARIANT.
    unsafe {
        *v = Variant::EMPTY;
        let n = node(this, N_SIMPLE);
        let r = with_node(n, |s, i| {
            let nd = &s.nodes[i];
            match id {
                P_CONTROL_TYPE => Variant::int(nd.control_type),
                P_NAME => Variant::str(&nd.name),
                P_HELP_TEXT if !nd.help.is_empty() => Variant::str(&nd.help),
                P_AUTOMATION_ID => Variant::str(&format!("dil-{}", n.id)),
                P_FRAMEWORK_ID => Variant::str("DIL"),
                P_IS_ENABLED => Variant::bool(nd.enabled),
                P_IS_CONTROL_ELEMENT | P_IS_CONTENT_ELEMENT => Variant::bool(true),
                P_HAS_KEYBOARD_FOCUS => Variant::bool(nd.focused),
                P_IS_KEYBOARD_FOCUSABLE => Variant::bool(nd.focusable),
                P_LOCALIZED_CONTROL_TYPE => Variant::str(&nd.localized_type),
                P_TOGGLE_STATE => nd.toggle.map_or(Variant::EMPTY, |t| Variant::int(t as i32)),
                P_VALUE_VALUE => nd.value.as_deref().map_or(Variant::EMPTY, Variant::str),
                P_VALUE_IS_READ_ONLY if nd.value.is_some() => Variant::bool(nd.read_only),
                P_EXPAND_COLLAPSE_STATE => nd.combo.map_or(Variant::EMPTY, |e| Variant::int(e as i32)),
                P_IS_OFFSCREEN => {
                    let mut rc = crate::win::Rect::default();
                    let off = s.hwnd == 0 || GetClientRect(s.hwnd as *mut c_void, &mut rc) == 0 || nd.x >= rc.right as f32 || nd.y >= rc.bottom as f32 || nd.x + nd.w <= 0.0 || nd.y + nd.h <= 0.0;
                    Variant::bool(off)
                }
                _ => Variant::EMPTY,
            }
        });
        match r {
            Ok(x) => *v = x,
            Err(hr) => return hr,
        }
    }
    S_OK
}

unsafe extern "system" fn ns_host(_: *mut c_void, p: *mut Obj) -> Hresult {
    // SAFETY: the caller's out pointer.
    unsafe { *p = null_mut() };
    S_OK
}

unsafe extern "system" fn nf_navigate(this: *mut c_void, dir: i32, out: *mut Obj) -> Hresult {
    // SAFETY: an interface of a live NodeProv; the caller's out pointer.
    unsafe {
        *out = null_mut();
        let n = node(this, N_FRAGMENT);
        let s = lock(&n.win);
        let Some(i) = at(&s, &n.hint, n.id) else { return UIA_E_ELEMENTNOTAVAILABLE };
        let nd = &s.nodes[i];
        let sib: &[i32] = if nd.parent < 0 { &s.top } else { &s.nodes[nd.parent as usize].children };
        let to = match dir {
            0 => {
                if nd.parent < 0 {
                    let r = *n.win.root.lock().unwrap_or_else(|p| p.into_inner());
                    if !r.is_null() {
                        root_query(base_of::<RootProv>(r, R_SIMPLE), &IID_FRAGMENT, out);
                    }
                    return S_OK;
                }
                Some(nd.parent)
            }
            3 => nd.children.first().copied(),
            4 => nd.children.last().copied(),
            1 | 2 => sib.iter().position(|&x| x as usize == i).and_then(|k| {
                let t = if dir == 1 { k as i32 + 1 } else { k as i32 - 1 };
                (t >= 0 && (t as usize) < sib.len()).then(|| sib[t as usize])
            }),
            _ => None,
        };
        if let Some(t) = to {
            *out = node_provider(&n.win, &s, t);
        }
    }
    S_OK
}

/// UiaAppendRuntimeId (3) and the element's own id.
unsafe extern "system" fn nf_runtime_id(this: *mut c_void, out: *mut *mut c_void) -> Hresult {
    // SAFETY: an interface of a live NodeProv; a SAFEARRAY of two VT_I4 the caller owns.
    unsafe {
        let n = node(this, N_FRAGMENT);
        let sa = SafeArrayCreateVector(VT_I4, 0, 2);
        if !sa.is_null() {
            let vals = [3i32, n.id + 1];
            for (k, v) in vals.iter().enumerate() {
                let i = k as i32;
                SafeArrayPutElement(sa, &i, v as *const i32 as *const c_void);
            }
        }
        *out = sa;
    }
    S_OK
}

unsafe extern "system" fn nf_bounds(this: *mut c_void, r: *mut UiaRect) -> Hresult {
    // SAFETY: an interface of a live NodeProv; the caller's UiaRect.
    unsafe {
        let n = node(this, N_FRAGMENT);
        match with_node(n, |s, i| client_origin(s.hwnd).map(|(x, y)| (x, y, s.nodes[i].clone()))) {
            Ok(Some((x, y, nd))) => {
                *r = UiaRect { left: x + nd.x as f64, top: y + nd.y as f64, width: nd.w as f64, height: nd.h as f64 };
                S_OK
            }
            Ok(None) => UIA_E_ELEMENTNOTAVAILABLE,
            Err(hr) => hr,
        }
    }
}

/// Focus, not a press: UIA asks for it before Invoke, and Narrator as it moves. A slider
/// takes the keyboard instead, so the arrows step it.
unsafe extern "system" fn nf_set_focus(this: *mut c_void) -> Hresult {
    // SAFETY: an interface of a live NodeProv.
    let n = unsafe { node(this, N_FRAGMENT) };
    let r = with_node(n, |s, i| {
        s.focused = i as i32;
        if s.nodes[i].adjustable {
            let it = s.nodes[i].item;
            s.focus_items.push(it);
        }
        s.hwnd
    });
    match r {
        Ok(h) => {
            post_null(h);
            S_OK
        }
        Err(hr) => hr,
    }
}

unsafe extern "system" fn nf_root(this: *mut c_void, out: *mut Obj) -> Hresult {
    // SAFETY: an interface of a live NodeProv; the window's root provider, if made.
    unsafe {
        let n = node(this, N_FRAGMENT);
        let r = *n.win.root.lock().unwrap_or_else(|p| p.into_inner());
        if r.is_null() {
            *out = null_mut();
            return UIA_E_ELEMENTNOTAVAILABLE;
        }
        root_query(base_of::<RootProv>(r, R_SIMPLE), &IID_FRAGMENT_ROOT, out)
    }
}

/// A tap at the node's centre, performed by the frame thread.
fn tap(n: &NodeProv, unless_expanded: Option<bool>) -> Hresult {
    let r = with_node(n, |s, i| {
        let nd = &s.nodes[i];
        if unless_expanded.is_some_and(|want| nd.combo == Some(want)) {
            return Ok(0);
        }
        if !nd.enabled {
            return Err(UIA_E_ELEMENTNOTENABLED);
        }
        let c = (nd.x + nd.w * 0.5, nd.y + nd.h * 0.5);
        s.taps.push(c);
        Ok(s.hwnd)
    });
    match r {
        Ok(Ok(h)) => {
            post_null(h);
            S_OK
        }
        Ok(Err(hr)) | Err(hr) => hr,
    }
}

unsafe extern "system" fn ni_invoke(this: *mut c_void) -> Hresult {
    // SAFETY: an interface of a live NodeProv.
    tap(unsafe { node(this, N_INVOKE) }, None)
}

unsafe extern "system" fn nt_toggle(this: *mut c_void) -> Hresult {
    // SAFETY: as above.
    tap(unsafe { node(this, N_TOGGLE) }, None)
}

unsafe extern "system" fn nt_state(this: *mut c_void, st: *mut i32) -> Hresult {
    // SAFETY: an interface of a live NodeProv; the caller's out word.
    unsafe {
        match with_node(node(this, N_TOGGLE), |s, i| s.nodes[i].toggle.unwrap_or(false)) {
            Ok(on) => {
                *st = on as i32;
                S_OK
            }
            Err(hr) => hr,
        }
    }
}

unsafe extern "system" fn nl_select(this: *mut c_void) -> Hresult {
    // SAFETY: an interface of a live NodeProv.
    tap(unsafe { node(this, N_SEL) }, None)
}

unsafe extern "system" fn nl_remove(_: *mut c_void) -> Hresult {
    S_OK
}

unsafe extern "system" fn nl_is_selected(this: *mut c_void, out: *mut i32) -> Hresult {
    // SAFETY: an interface of a live NodeProv; the caller's out word.
    unsafe {
        match with_node(node(this, N_SEL), |s, i| s.nodes[i].radio.unwrap_or(false)) {
            Ok(on) => {
                *out = on as i32;
                S_OK
            }
            Err(hr) => hr,
        }
    }
}

unsafe extern "system" fn nl_container(_: *mut c_void, out: *mut Obj) -> Hresult {
    // SAFETY: the caller's out pointer.
    unsafe { *out = null_mut() };
    S_OK
}

/// Read out, not written: the text is typed with the keyboard, a slider stepped with the
/// arrows.
unsafe extern "system" fn nv_set(_: *mut c_void, _: *const u16) -> Hresult {
    UIA_E_NOTSUPPORTED
}

unsafe extern "system" fn nv_get(this: *mut c_void, out: *mut *mut u16) -> Hresult {
    // SAFETY: an interface of a live NodeProv; a BSTR the caller owns.
    unsafe {
        *out = null_mut();
        match with_node(node(this, N_VALUE), |s, i| s.nodes[i].value.clone().unwrap_or_default()) {
            Ok(v) => {
                *out = bstr(&v);
                if out.is_null() { E_OUTOFMEMORY } else { S_OK }
            }
            Err(hr) => hr,
        }
    }
}

unsafe extern "system" fn nv_read_only(this: *mut c_void, out: *mut i32) -> Hresult {
    // SAFETY: an interface of a live NodeProv; the caller's out word.
    unsafe {
        match with_node(node(this, N_VALUE), |s, i| s.nodes[i].read_only) {
            Ok(r) => {
                *out = r as i32;
                S_OK
            }
            Err(hr) => hr,
        }
    }
}

unsafe extern "system" fn ne_expand(this: *mut c_void) -> Hresult {
    // SAFETY: an interface of a live NodeProv.
    tap(unsafe { node(this, N_EXPAND) }, Some(true))
}

unsafe extern "system" fn ne_collapse(this: *mut c_void) -> Hresult {
    // SAFETY: as above.
    tap(unsafe { node(this, N_EXPAND) }, Some(false))
}

unsafe extern "system" fn ne_state(this: *mut c_void, st: *mut i32) -> Hresult {
    // SAFETY: an interface of a live NodeProv; the caller's out word.
    unsafe {
        match with_node(node(this, N_EXPAND), |s, i| s.nodes[i].combo.unwrap_or(false)) {
            Ok(on) => {
                *st = on as i32;
                S_OK
            }
            Err(hr) => hr,
        }
    }
}

static NODE_SIMPLE: SimpleVtbl<c_void> = SimpleVtbl { qi: ns_qi, add_ref: ns_add, release: ns_rel, get_options: rs_options, get_pattern: ns_pattern, get_property: ns_property, get_host: ns_host };
static NODE_FRAGMENT: FragmentVtbl<c_void> = FragmentVtbl { qi: nf_qi, add_ref: nf_add, release: nf_rel, navigate: nf_navigate, get_runtime_id: nf_runtime_id, get_bounds: nf_bounds, get_embedded: rf_embedded, set_focus: nf_set_focus, get_root: nf_root };
static NODE_INVOKE: OneVtbl<c_void> = OneVtbl { qi: ni_qi, add_ref: ni_add, release: ni_rel, call: ni_invoke };
static NODE_TOGGLE: ToggleVtbl<c_void> = ToggleVtbl { qi: nt_qi, add_ref: nt_add, release: nt_rel, toggle: nt_toggle, get_state: nt_state };
static NODE_SEL: SelVtbl<c_void> = SelVtbl { qi: nl_qi, add_ref: nl_add, release: nl_rel, select: nl_select, add: nl_select, remove: nl_remove, is_selected: nl_is_selected, container: nl_container };
static NODE_VALUE: ValueVtbl<c_void> = ValueVtbl { qi: nv_qi, add_ref: nv_add, release: nv_rel, set_value: nv_set, get_value: nv_get, read_only: nv_read_only };
static NODE_EXPAND: ExpandVtbl<c_void> = ExpandVtbl { qi: ne_qi, add_ref: ne_add, release: ne_rel, expand: ne_expand, collapse: ne_collapse, get_state: ne_state };

/// A new provider of the node at `index` now, bound to its element id, as its Fragment
/// interface with one reference; null when there is none. Called with the lock held.
fn node_provider(w: &Arc<Win>, s: &Shared, index: i32) -> Obj {
    if index < 0 || index as usize >= s.ids.len() {
        return null_mut();
    }
    let b = Box::into_raw(Box::new(NodeProv {
        v_simple: &NODE_SIMPLE,
        v_fragment: &NODE_FRAGMENT,
        v_invoke: &NODE_INVOKE,
        v_toggle: &NODE_TOGGLE,
        v_sel: &NODE_SEL,
        v_value: &NODE_VALUE,
        v_expand: &NODE_EXPAND,
        refs: AtomicU32::new(1),
        win: w.clone(),
        hint: AtomicI32::new(index),
        id: s.ids[index as usize],
    }));
    iface(b, N_FRAGMENT)
}

/// An interface pointer of ours as its IRawElementProviderSimple, with a reference of its
/// own; `p` keeps its reference.
fn simple_of(p: Obj) -> Obj {
    if p.is_null() {
        return null_mut();
    }
    let mut out = null_mut();
    // SAFETY: IUnknown::QueryInterface (slot 0) on a live interface of ours.
    unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(p, 0)(p, &IID_SIMPLE, &mut out) };
    out
}

fn release(p: Obj) {
    if !p.is_null() {
        // SAFETY: IUnknown::Release (slot 2) on a reference we hold.
        unsafe { slot::<unsafe extern "system" fn(Obj) -> u32>(p, 2)(p) };
    }
}

// ---- the host's side ----

impl Win {
    pub fn new(hwnd: Hwnd, title: &str) -> Arc<Win> {
        Arc::new(Win { s: Mutex::new(Shared { hwnd: hwnd.0, title: title.to_string(), focused: -1, ..Shared::default() }), asked: AtomicBool::new(false), root: Mutex::new(null_mut()) })
    }

    pub fn set_title(&self, title: &str) {
        lock(self).title = title.to_string();
    }

    /// Whether a client has asked for this window's tree.
    pub fn asked(&self) -> bool {
        self.asked.load(Ordering::Acquire)
    }

    pub fn node_count(&self) -> usize {
        lock(self).nodes.len()
    }

    /// WM_GETOBJECT: the root provider for UiaRootObjectId; None for any other object
    /// (the caller then goes on to DefWindowProc).
    pub fn on_getobject(self: &Arc<Self>, wp: usize, lp: isize) -> Option<isize> {
        if lp as i32 != ROOT_OBJECT_ID as i32 {
            return None;
        }
        let hwnd = lock(self).hwnd;
        // the first ask: an idle app draws no frames, so one is wanted to publish the tree
        if !self.asked.swap(true, Ordering::AcqRel) {
            post_null(hwnd);
        }
        let mut r = self.root.lock().unwrap_or_else(|p| p.into_inner());
        if r.is_null() {
            let b = Box::into_raw(Box::new(RootProv { v_simple: &ROOT_SIMPLE, v_fragment: &ROOT_FRAGMENT, v_root: &ROOT_ROOT, refs: AtomicU32::new(1), win: self.clone() }));
            *r = iface(b, R_SIMPLE);
        }
        let simple = *r;
        drop(r);
        // SAFETY: our root provider's IRawElementProviderSimple; UIA takes its own reference.
        Some(unsafe { UiaReturnRawElementProvider(hwnd as *mut c_void, wp, lp, simple) })
    }

    /// The window is going: what UIA holds is let go of, the snapshot emptied.
    pub fn detach(&self) {
        let hwnd = lock(self).hwnd;
        let r = std::mem::replace(&mut *self.root.lock().unwrap_or_else(|p| p.into_inner()), null_mut());
        if self.asked() && hwnd != 0 {
            // SAFETY: a plain call releasing what UIA holds of the window; then our root
            // disconnected from its clients.
            unsafe {
                UiaReturnRawElementProvider(hwnd as *mut c_void, 0, 0, null_mut());
                if !r.is_null() {
                    UiaDisconnectProvider(r);
                }
            }
        }
        release(r);
        let mut s = lock(self);
        *s = Shared { focused: -1, ..Shared::default() };
    }

    /// The taps clients asked for since the last call, client px.
    pub fn take_taps(&self) -> Vec<(f32, f32)> {
        std::mem::take(&mut lock(self).taps)
    }

    /// The sliders a client moved to, to give the keyboard.
    pub fn take_focus_items(&self) -> Vec<u64> {
        std::mem::take(&mut lock(self).focus_items)
    }

    /// The tree as the frame built it, published: element ids kept per item, and the
    /// events raised (structure, the changed properties, focus, an announcement).
    pub fn publish(self: &Arc<Self>, fresh: Vec<Node>, ids: Vec<i32>, focus: i32, last_focus: i32, announce: &str) {
        let listening = {
            // SAFETY: a plain query.
            unsafe { UiaClientsAreListening() != 0 }
        };
        let mut events: Vec<(Obj, i32, Variant, Variant)> = Vec::new();
        let mut focused: Obj = null_mut();
        let structure;
        {
            let mut s = lock(self);
            let was = std::mem::take(&mut s.nodes);
            let same_items = was.len() == fresh.len() && was.iter().zip(&fresh).all(|(a, b)| a.item == b.item);
            structure = !same_items || was.iter().zip(&fresh).any(|(a, b)| a.parent != b.parent || a.control_type != b.control_type || a.children != b.children);
            s.nodes = fresh;
            s.ids = ids;
            s.top = s.nodes.iter().enumerate().filter(|n| n.1.parent < 0).map(|n| n.0 as i32).collect();
            s.focused = focus;
            if listening {
                for (i, (a, b)) in s.nodes.iter().zip(&was).enumerate() {
                    if a.item != b.item || a.control_type != b.control_type {
                        continue;
                    }
                    let start = events.len();
                    let mut add = |id: i32, before: Variant, after: Variant| events.push((null_mut(), id, before, after));
                    if a.toggle.is_some() && a.toggle != b.toggle {
                        add(P_TOGGLE_STATE, Variant::int(b.toggle.unwrap_or(false) as i32), Variant::int(a.toggle.unwrap_or(false) as i32));
                    }
                    if a.name != b.name {
                        add(P_NAME, Variant::str(&b.name), Variant::str(&a.name));
                    }
                    if a.value.is_some() && a.value != b.value {
                        add(P_VALUE_VALUE, Variant::str(b.value.as_deref().unwrap_or("")), Variant::str(a.value.as_deref().unwrap_or("")));
                    }
                    if a.combo.is_some() && a.combo != b.combo {
                        add(P_EXPAND_COLLAPSE_STATE, Variant::int(b.combo.unwrap_or(false) as i32), Variant::int(a.combo.unwrap_or(false) as i32));
                    }
                    for e in &mut events[start..] {
                        e.0 = node_provider(self, &s, i as i32);
                    }
                }
                if focus >= 0 && focus != last_focus {
                    focused = node_provider(self, &s, focus);
                }
            }
        }
        if !listening {
            return;
        }
        let root = *self.root.lock().unwrap_or_else(|p| p.into_inner());
        if structure && !root.is_null() {
            // SAFETY: our root's Simple interface; ChildrenInvalidated.
            unsafe { UiaRaiseStructureChangedEvent(root, 1, null_mut(), 0) };
        }
        for (p, id, mut before, mut after) in events {
            let simple = simple_of(p);
            if !simple.is_null() {
                // SAFETY: a provider of ours and two VARIANTs we own, cleared after.
                unsafe { UiaRaiseAutomationPropertyChangedEvent(simple, id, before, after) };
            }
            release(simple);
            release(p);
            // SAFETY: VARIANTs we made (a BSTR in them freed).
            unsafe {
                VariantClear(&mut before);
                VariantClear(&mut after);
            }
        }
        if !focused.is_null() {
            let simple = simple_of(focused);
            if !simple.is_null() {
                // SAFETY: a provider of ours.
                unsafe { UiaRaiseAutomationEvent(simple, EV_FOCUS_CHANGED) };
            }
            release(simple);
            release(focused);
        }
        // An alert that appeared or changed (a toast): said without moving
        // (UiaRaiseNotificationEvent, Windows 10 1709's, looked up).
        if !announce.is_empty() && !root.is_null() {
            type Notify = unsafe extern "system" fn(Obj, i32, i32, *mut u16, *mut u16) -> Hresult;
            if let Some(p) = crate::win32_proc("uiautomationcore.dll", c"UiaRaiseNotificationEvent") {
                // SAFETY: its signature; two BSTRs we free after. NotificationKind_Other
                // (4), NotificationProcessing_ImportantMostRecent (1).
                unsafe {
                    let f = core::mem::transmute::<*mut c_void, Notify>(p);
                    let (text, id) = (bstr(announce), bstr("dil.alert"));
                    f(root, 4, 1, text, id);
                    SysFreeString(text);
                    SysFreeString(id);
                }
            }
        }
    }
}
