//! A progress bar on a window's taskbar button (DIL's dil_taskbar_progress_win32.cpp):
//! ITaskbarList3, made once and again after a failure (no Explorer), at most every two
//! seconds.

use crate::com::{Com, Guid, Hresult, Obj, slot};
use crate::win::Hwnd;
use core::ffi::c_void;
use std::cell::RefCell;

const CLSID_TASKBAR_LIST: Guid = Guid(0x56FD_F344, 0xFD6D, 0x11D0, [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90]);
const IID_ITASKBAR_LIST3: Guid = Guid(0xEA1A_FB91, 0x9E28, 0x4B86, [0x90, 0xE9, 0x9E, 0x9F, 0x8A, 0x5E, 0xEF, 0xAF]);
const SLOT_HR_INIT: usize = 3;
const SLOT_SET_PROGRESS_VALUE: usize = 9;
const SLOT_SET_PROGRESS_STATE: usize = 10;

pub const TBPF_NOPROGRESS: u32 = 0;
pub const TBPF_INDETERMINATE: u32 = 1;
pub const TBPF_NORMAL: u32 = 2;
pub const TBPF_ERROR: u32 = 4;
pub const TBPF_PAUSED: u32 = 8;

#[link(name = "user32")]
unsafe extern "system" {
    fn ChangeWindowMessageFilterEx(h: *mut c_void, msg: u32, action: u32, info: *mut c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTickCount64() -> u64;
}

#[derive(Default)]
struct List {
    list: Option<Com>,
    tried: bool,
    tried_at: u64,
}

thread_local! {
    static LIST: RefCell<List> = RefCell::new(List::default());
}

fn now() -> u64 {
    // SAFETY: a plain query.
    unsafe { GetTickCount64() }
}

/// The shell's taskbar list: made when first asked, again after a failure at most every
/// two seconds. None when there is no Explorer.
fn with_list<R>(f: impl FnOnce(&Com) -> R) -> Option<R> {
    LIST.with(|l| {
        let mut l = l.borrow_mut();
        if l.tried && l.list.is_none() && now() - l.tried_at >= 2000 {
            l.tried = false;
        }
        if !l.tried {
            l.tried = true;
            l.tried_at = now();
            let _apt = crate::com::Apartment::new(); // the frame thread has an STA already (OLE)
            if let Ok(c) = Com::create(&CLSID_TASKBAR_LIST, &IID_ITASKBAR_LIST3, true) {
                // SAFETY: ITaskbarList::HrInit on a live object.
                let hr = unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(c.0, SLOT_HR_INIT)(c.0) };
                if hr >= 0 {
                    l.list = Some(c);
                }
            }
        }
        l.list.as_ref().map(f)
    })
}

/// The taskbar list is let go (a new button, maybe a new Explorer): made afresh next time.
pub fn drop_list() {
    LIST.with(|l| *l.borrow_mut() = List::default());
}

/// The state TBPF_*, and with a value (0..10000) first when `value` is Some: the value
/// turns a bar that was not up normal, and the state after it holds.
pub fn set(h: Hwnd, state: u32, value: Option<u64>) {
    with_list(|c| {
        // SAFETY: ITaskbarList3::SetProgressValue / SetProgressState on a live object.
        unsafe {
            if let Some(v) = value {
                slot::<unsafe extern "system" fn(Obj, *mut c_void, u64, u64) -> Hresult>(c.0, SLOT_SET_PROGRESS_VALUE)(c.0, h.0 as *mut c_void, v, 10000);
            }
            slot::<unsafe extern "system" fn(Obj, *mut c_void, u32) -> Hresult>(c.0, SLOT_SET_PROGRESS_STATE)(c.0, h.0 as *mut c_void, state);
        }
    });
}

/// "TaskbarButtonCreated" let through to an elevated window from a non-elevated Explorer.
pub fn allow_message(h: Hwnd, msg: u32) {
    if msg != 0 {
        // SAFETY: MSGFLT_ALLOW (1) for one message on our window.
        unsafe { ChangeWindowMessageFilterEx(h.0 as *mut c_void, msg, 1, core::ptr::null_mut()) };
    }
}
