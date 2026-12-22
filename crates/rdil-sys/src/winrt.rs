//! WinRT through its raw ABI, as DIL does with WRL (no C++/WinRT, no exceptions): an
//! HSTRING, the apartment, a class's activation factory or a fresh instance, and the
//! toast notifications rdil-notify raises (DIL's dil_notify_win32.cpp). The interfaces'
//! IIDs and slot numbers come from the Windows SDK's headers (tools/winrt/iface.py prints
//! them); slot 6 is the first method after IInspectable's.

use crate::com::{Com, Guid, Hresult, Obj, SLOT_QUERY, slot};
use core::ffi::c_void;
use core::ptr::{null, null_mut};

pub(crate) type Hstring = *mut c_void;

#[link(name = "runtimeobject")]
unsafe extern "system" {
    fn RoInitialize(kind: u32) -> Hresult;
    fn RoGetActivationFactory(class: Hstring, iid: *const Guid, out: *mut Obj) -> Hresult;
    fn RoActivateInstance(class: Hstring, out: *mut Obj) -> Hresult;
    fn WindowsCreateString(s: *const u16, n: u32, out: *mut Hstring) -> Hresult;
    fn WindowsDeleteString(s: Hstring) -> Hresult;
    fn WindowsGetStringRawBuffer(s: Hstring, n: *mut u32) -> *const u16;
}

/// An HSTRING this side owns: deleted when it goes.
pub(crate) struct HString(pub(crate) Hstring);

impl HString {
    pub(crate) fn new(s: &str) -> HString {
        let w: Vec<u16> = s.encode_utf16().collect();
        let mut h = null_mut();
        // SAFETY: `w` lives across the call; the string is copied into the new HSTRING.
        let _ = unsafe { WindowsCreateString(if w.is_empty() { null() } else { w.as_ptr() }, w.len() as u32, &mut h) };
        HString(h)
    }
}

impl Drop for HString {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the HSTRING this made (or was handed), deleted once.
            unsafe { WindowsDeleteString(self.0) };
        }
    }
}

/// An HSTRING handed back by a call: its text, and it deleted.
pub(crate) fn take_string(h: Hstring) -> String {
    if h.is_null() {
        return String::new();
    }
    let owned = HString(h);
    let mut n = 0u32;
    // SAFETY: a live HSTRING; the buffer is valid for `n` units while it lives.
    let p = unsafe { WindowsGetStringRawBuffer(owned.0, &mut n) };
    if p.is_null() {
        return String::new();
    }
    // SAFETY: as above.
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n as usize) })
}

/// The thread in the multithreaded apartment, or the one it already chose.
pub(crate) fn init_apartment() {
    // SAFETY: a plain call; RO_INIT_MULTITHREADED is 1.
    let _ = unsafe { RoInitialize(1) };
}

pub(crate) fn factory(class: &str, iid: &Guid) -> Option<Com> {
    init_apartment();
    let name = HString::new(class);
    let mut out = null_mut();
    // SAFETY: writes one reference of `iid` or nothing.
    let hr = unsafe { RoGetActivationFactory(name.0, iid, &mut out) };
    Com::made(hr, out).ok()
}

fn activate(class: &str) -> Option<Com> {
    init_apartment();
    let name = HString::new(class);
    let mut out = null_mut();
    // SAFETY: writes one IInspectable reference or nothing.
    let hr = unsafe { RoActivateInstance(name.0, &mut out) };
    Com::made(hr, out).ok()
}

pub(crate) fn query(c: &Com, iid: &Guid) -> Option<Com> {
    let mut out = null_mut();
    // SAFETY: IUnknown::QueryInterface on a live object.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(c.0, SLOT_QUERY)(c.0, iid, &mut out) };
    Com::made(hr, out).ok()
}

/// A method taking nothing and writing one interface.
pub(crate) fn get_obj(c: &Com, i: usize) -> Option<Com> {
    let mut out = null_mut();
    // SAFETY: the caller names a slot of that shape.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj) -> Hresult>(c.0, i)(c.0, &mut out) };
    Com::made(hr, out).ok()
}

pub(crate) fn call_obj(c: &Com, i: usize, arg: &Com) -> bool {
    // SAFETY: the caller names a slot taking one interface pointer.
    unsafe { slot::<unsafe extern "system" fn(Obj, Obj) -> Hresult>(c.0, i)(c.0, arg.0) >= 0 }
}

pub(crate) fn call_str(c: &Com, i: usize, s: &str) -> bool {
    let h = HString::new(s);
    // SAFETY: the caller names a slot taking one HSTRING, which lives across the call.
    unsafe { slot::<unsafe extern "system" fn(Obj, Hstring) -> Hresult>(c.0, i)(c.0, h.0) >= 0 }
}

pub(crate) const fn g(a: u32, b: u16, c: u16, d: [u8; 8]) -> Guid {
    Guid(a, b, c, d)
}

// windows.ui.notifications.h, windows.data.xml.dom.h
const IID_TOAST_MANAGER_STATICS: Guid = g(0x50ac103f, 0xd235, 0x4598, [0xbb, 0xef, 0x98, 0xfe, 0x4d, 0x1a, 0x3a, 0xd4]);
const IID_TOAST_MANAGER_STATICS2: Guid = g(0x7ab93c52, 0x0e48, 0x4750, [0xba, 0x9d, 0x1a, 0x41, 0x13, 0x98, 0x18, 0x47]);
const IID_TOAST_FACTORY: Guid = g(0x04124b20, 0x82c6, 0x4229, [0xb1, 0x09, 0xfd, 0x9e, 0xd4, 0x66, 0x2b, 0x53]);
const IID_TOAST2: Guid = g(0x9dfb9fd1, 0x143a, 0x490e, [0x90, 0xbf, 0xb9, 0xfb, 0xa7, 0x13, 0x2d, 0xe7]);
const IID_SCHEDULED_FACTORY: Guid = g(0xe7bed191, 0x0bb9, 0x4189, [0x83, 0x94, 0x31, 0x76, 0x1b, 0x47, 0x6f, 0xd7]);
const IID_SCHEDULED2: Guid = g(0xa66ea09c, 0x31b4, 0x43b0, [0xb5, 0xdd, 0x7a, 0x40, 0xe8, 0x53, 0x63, 0xb1]);
const IID_XML_DOCUMENT: Guid = g(0xf7f3a506, 0x1e87, 0x42d6, [0xbc, 0xfb, 0xb8, 0xc8, 0x09, 0xfa, 0x54, 0x94]);
const IID_XML_DOCUMENT_IO: Guid = g(0x6cd0e74e, 0xee65, 0x4489, [0x9e, 0xbf, 0xca, 0x43, 0xe8, 0x7b, 0xa6, 0x37]);

const CLASS_MANAGER: &str = "Windows.UI.Notifications.ToastNotificationManager";
const CLASS_TOAST: &str = "Windows.UI.Notifications.ToastNotification";
const CLASS_SCHEDULED: &str = "Windows.UI.Notifications.ScheduledToastNotification";
const CLASS_XML: &str = "Windows.Data.Xml.Dom.XmlDocument";

/// The toasts of one AppUserModelID.
pub struct Toasts {
    aumid: String,
}

/// Why a toast did not go out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastError {
    /// no notifier for the id (WinRT missing, or the id refused)
    Notifier,
    /// the XML did not load
    Xml,
    /// the notifier would not take it
    Refused,
}

impl Toasts {
    pub fn new(aumid: &str) -> Toasts {
        Toasts { aumid: aumid.to_string() }
    }

    fn manager() -> Option<Com> {
        factory(CLASS_MANAGER, &IID_TOAST_MANAGER_STATICS)
    }

    fn notifier(&self) -> Option<Com> {
        let m = Self::manager()?;
        let id = HString::new(&self.aumid);
        let mut out = null_mut();
        // SAFETY: IToastNotificationManagerStatics::CreateToastNotifierWithId (slot 7).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Hstring, *mut Obj) -> Hresult>(m.0, 7)(m.0, id.0, &mut out) };
        Com::made(hr, out).ok()
    }

    fn history() -> Option<Com> {
        let m2 = query(&Self::manager()?, &IID_TOAST_MANAGER_STATICS2)?;
        get_obj(&m2, 6) // get_History
    }

    fn xml(text: &str) -> Result<Com, ToastError> {
        let inst = activate(CLASS_XML).ok_or(ToastError::Xml)?;
        let io = query(&inst, &IID_XML_DOCUMENT_IO).ok_or(ToastError::Xml)?;
        let doc = query(&inst, &IID_XML_DOCUMENT).ok_or(ToastError::Xml)?;
        // IXmlDocumentIO::LoadXml (slot 6)
        if !call_str(&io, 6, text) {
            return Err(ToastError::Xml);
        }
        Ok(doc)
    }

    /// Shows a toast of this XML under `tag` and `group`; `quiet` replaces one already up
    /// without popping up.
    pub fn show(&self, xml: &str, tag: &str, group: &str, quiet: bool) -> Result<(), ToastError> {
        let nt = self.notifier().ok_or(ToastError::Notifier)?;
        let doc = Self::xml(xml)?;
        let f = factory(CLASS_TOAST, &IID_TOAST_FACTORY).ok_or(ToastError::Notifier)?;
        let mut out = null_mut();
        // SAFETY: IToastNotificationFactory::CreateToastNotification (slot 6).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *mut Obj) -> Hresult>(f.0, 6)(f.0, doc.0, &mut out) };
        let toast = Com::made(hr, out).map_err(|_| ToastError::Xml)?;
        if let Some(t2) = query(&toast, &IID_TOAST2) {
            call_str(&t2, 6, tag); // put_Tag
            call_str(&t2, 8, group); // put_Group
            if quiet {
                // SAFETY: IToastNotification2::put_SuppressPopup (slot 10), a WinRT boolean (one byte).
                unsafe { slot::<unsafe extern "system" fn(Obj, u8) -> Hresult>(t2.0, 10)(t2.0, 1) };
            }
        }
        // IToastNotifier::Show (slot 6)
        if call_obj(&nt, 6, &toast) { Ok(()) } else { Err(ToastError::Refused) }
    }

    /// Queues a toast of this XML at each of `at_unix_ms` (the shell raises it with the app
    /// closed), under the id, tag and group given.
    pub fn schedule(&self, xml: &str, id: &str, group: &str, at_unix_ms: &[i64]) -> Result<(), ToastError> {
        let nt = self.notifier().ok_or(ToastError::Notifier)?;
        let f = factory(CLASS_SCHEDULED, &IID_SCHEDULED_FACTORY).ok_or(ToastError::Notifier)?;
        let doc = Self::xml(xml)?;
        for &at in at_unix_ms {
            // 100 ns ticks since 1601, UTC
            let when = at * 10_000 + 116_444_736_000_000_000;
            let mut out = null_mut();
            // SAFETY: IScheduledToastNotificationFactory::CreateScheduledToastNotification
            // (slot 6): the document, a DateTime (one i64) by value.
            let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, i64, *mut Obj) -> Hresult>(f.0, 6)(f.0, doc.0, when, &mut out) };
            let s = Com::made(hr, out).map_err(|_| ToastError::Xml)?;
            call_str(&s, 10, id); // put_Id
            if let Some(s2) = query(&s, &IID_SCHEDULED2) {
                call_str(&s2, 6, id); // put_Tag
                call_str(&s2, 8, group); // put_Group
            }
            // IToastNotifier::AddToSchedule (slot 9)
            if !call_obj(&nt, 9, &s) {
                return Err(ToastError::Refused);
            }
        }
        Ok(())
    }

    /// The ids of what is on the schedule, one a toast queued.
    pub fn scheduled(&self) -> Vec<String> {
        let mut out = Vec::new();
        let Some(nt) = self.notifier() else { return out };
        let Some(list) = get_obj(&nt, 11) else { return out };
        let mut n = 0u32;
        // SAFETY: IVectorView::get_Size (slot 7).
        unsafe { slot::<unsafe extern "system" fn(Obj, *mut u32) -> Hresult>(list.0, 7)(list.0, &mut n) };
        for i in 0..n {
            let mut o = null_mut();
            // SAFETY: IVectorView::GetAt (slot 6).
            let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut Obj) -> Hresult>(list.0, 6)(list.0, i, &mut o) };
            let Ok(s) = Com::made(hr, o) else { continue };
            let mut h = null_mut();
            // SAFETY: IScheduledToastNotification::get_Id (slot 11).
            unsafe { slot::<unsafe extern "system" fn(Obj, *mut Hstring) -> Hresult>(s.0, 11)(s.0, &mut h) };
            out.push(take_string(h));
        }
        out
    }

    /// Takes the scheduled toasts of this id off the schedule; every one with "".
    pub fn unschedule(&self, id: &str) {
        let Some(nt) = self.notifier() else { return };
        // IToastNotifier::GetScheduledToastNotifications (slot 11): an IVectorView
        let Some(list) = get_obj(&nt, 11) else { return };
        let mut n = 0u32;
        // SAFETY: IVectorView::get_Size (slot 7).
        unsafe { slot::<unsafe extern "system" fn(Obj, *mut u32) -> Hresult>(list.0, 7)(list.0, &mut n) };
        for i in 0..n {
            let mut out = null_mut();
            // SAFETY: IVectorView::GetAt (slot 6).
            let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut Obj) -> Hresult>(list.0, 6)(list.0, i, &mut out) };
            let Ok(s) = Com::made(hr, out) else { continue };
            let mut h = null_mut();
            // SAFETY: IScheduledToastNotification::get_Id (slot 11).
            unsafe { slot::<unsafe extern "system" fn(Obj, *mut Hstring) -> Hresult>(s.0, 11)(s.0, &mut h) };
            if id.is_empty() || take_string(h) == id {
                call_obj(&nt, 10, &s); // RemoveFromSchedule
            }
        }
    }

    /// Takes one down from the action centre.
    pub fn remove(&self, tag: &str, group: &str) {
        let Some(h) = Self::history() else { return };
        let (t, g, a) = (HString::new(tag), HString::new(group), HString::new(&self.aumid));
        // SAFETY: IToastNotificationHistory::RemoveGroupedTagWithId (slot 8), the HSTRINGs live across it.
        unsafe { slot::<unsafe extern "system" fn(Obj, Hstring, Hstring, Hstring) -> Hresult>(h.0, 8)(h.0, t.0, g.0, a.0) };
    }

    /// Takes every one of this id down.
    pub fn clear(&self) {
        if let Some(h) = Self::history() {
            call_str(&h, 12, &self.aumid); // ClearWithId
        }
    }

    /// The notifier's NotificationSetting: 0 enabled, 1 disabled for the app, 2 for the
    /// user, 3 by group policy, 4 by the manifest. None without a notifier; Some(None) when
    /// it cannot say (an app the shell has not listed yet: it lists one after its first
    /// toast).
    pub fn setting(&self) -> Option<Option<i32>> {
        let nt = self.notifier()?;
        let mut v = 0i32;
        // SAFETY: IToastNotifier::get_Setting (slot 8): an enum (i32).
        Some((unsafe { slot::<unsafe extern "system" fn(Obj, *mut i32) -> Hresult>(nt.0, 8)(nt.0, &mut v) } >= 0).then_some(v))
    }
}
