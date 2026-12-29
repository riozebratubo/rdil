//! The menu of the program's taskbar button (Windows' jump list): categories of links, each the
//! program started again with one argument. Kept by the shell under the id it gives the exe by
//! its path (no AppUserModelID is set), so a program pinned to the taskbar stays one button.

use crate::com::{Com, Guid, Hresult, Obj, slot};
use core::ptr::null_mut;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

const CLSID_DESTINATION_LIST: Guid = Guid(0x77F1_0CF0, 0x3DB5, 0x4966, [0xB5, 0x20, 0xB7, 0xC5, 0x4F, 0xD3, 0x5E, 0xD6]);
const IID_CUSTOM_DESTINATION_LIST: Guid = Guid(0x6332_DEBF, 0x87B5, 0x4670, [0x90, 0xC0, 0x5E, 0x57, 0xB4, 0x08, 0xA4, 0x9E]);
const CLSID_OBJECT_COLLECTION: Guid = Guid(0x2D34_68C1, 0x36A7, 0x43B6, [0xAC, 0x24, 0xD3, 0xF0, 0x2F, 0xD9, 0x60, 0x7A]);
const IID_OBJECT_COLLECTION: Guid = Guid(0x5632_B1A4, 0xE38A, 0x400A, [0x92, 0x8A, 0xD4, 0xCD, 0x63, 0x23, 0x02, 0x95]);
const IID_OBJECT_ARRAY: Guid = Guid(0x92CA_9DCD, 0x5622, 0x4BBA, [0xA8, 0x05, 0x5E, 0x9F, 0x54, 0x1B, 0xD8, 0xC9]);
const CLSID_SHELL_LINK: Guid = Guid(0x0002_1401, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_SHELL_LINK_W: Guid = Guid(0x0002_14F9, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_PROPERTY_STORE: Guid = Guid(0x886D_8EEB, 0x8CF2, 0x4446, [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99]);

/// The person has Windows show no recently opened items in these lists: it then takes no
/// category of a program's own either.
const E_ACCESSDENIED: Hresult = 0x8007_0005_u32 as i32;
const VT_LPWSTR: u16 = 31;
/// The longest description a link takes.
const INFOTIPSIZE: usize = 1024;

#[repr(C)]
struct PropertyKey {
    fmtid: Guid,
    pid: u32,
}

/// System.Title: what a link is shown as in the list.
const TITLE: PropertyKey = PropertyKey { fmtid: Guid(0xF29F_85E0, 0x4FF9, 0x1068, [0xAB, 0x91, 0x08, 0x00, 0x2B, 0x27, 0xB3, 0xD9]), pid: 2 };

/// A PROPVARIANT holding a text of the caller's (never cleared: nothing of it is the shell's).
#[repr(C)]
struct TextVariant {
    vt: u16,
    reserved: [u16; 3],
    text: *const u16,
    rest: usize,
}

/// One row of the list: the program started with `argument`, shown as `title`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub argument: std::ffi::OsString,
    pub title: String,
    /// the tip shown over it
    pub tip: std::ffi::OsString,
    /// the file its icon is in, and which of them
    pub icon: (std::ffi::OsString, i32),
}

/// A category of the list.
#[derive(Clone, Debug)]
pub struct Category {
    pub name: String,
    pub links: Vec<Link>,
    /// the most of them shown
    pub most: usize,
    /// Where Windows takes no category (see E_ACCESSDENIED): shown as the list's tasks, without
    /// the heading. False: left out, as the person asked -- what a record of opened items is.
    pub or_tasks: bool,
}

fn wz(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

/// `text` as the one argument of a command line: quoted, and the backslashes before the
/// closing quote doubled (`"C:\"` would read as `C:"` otherwise).
fn as_argument(text: &OsStr) -> Vec<u16> {
    let (quote, slash) = (u16::from(b'"'), u16::from(b'\\'));
    let t: Vec<u16> = text.encode_wide().collect();
    let slashes = t.iter().rev().take_while(|&&c| c == slash).count();
    let mut out = vec![quote];
    out.extend(&t);
    out.extend(std::iter::repeat_n(slash, slashes));
    out.push(quote);
    out
}

fn folded(argument: &[u16]) -> String {
    String::from_utf16_lossy(argument).to_lowercase()
}

fn checked(hr: Hresult) -> Result<(), Hresult> {
    if hr < 0 { Err(hr) } else { Ok(()) }
}

fn query(c: &Com, iid: &Guid) -> Result<Com, Hresult> {
    let mut out: Obj = null_mut();
    // SAFETY: IUnknown::QueryInterface (slot 0) on a live object, writing one reference or nothing.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(c.0, 0)(c.0, iid, &mut out) };
    Com::made(hr, out)
}

/// An IShellLinkW text setter: SetDescription (7), SetArguments (11), SetPath (20).
fn set_text(link: &Com, method: usize, text: &[u16]) -> Result<(), Hresult> {
    debug_assert!(matches!(method, 7 | 11 | 20) && text.last() == Some(&0));
    // SAFETY: the three slots take one NUL-terminated text, which outlives the call.
    checked(unsafe { slot::<unsafe extern "system" fn(Obj, *const u16) -> Hresult>(link.0, method)(link.0, text.as_ptr()) })
}

fn shell_link(exe: &[u16], of: &Link) -> Result<Com, Hresult> {
    let link = Com::create(&CLSID_SHELL_LINK, &IID_SHELL_LINK_W, true)?;
    set_text(&link, 20, exe)?;
    let mut argument = as_argument(&of.argument);
    argument.push(0);
    set_text(&link, 11, &argument)?;
    let tip = wz(&of.tip);
    let _ = set_text(&link, 7, if tip.len() <= INFOTIPSIZE { &tip } else { &[0] });
    let icon = wz(&of.icon.0);
    // SAFETY: IShellLinkW::SetIconLocation (slot 17) with a NUL-terminated path that outlives
    // the call. (Refused: the program's own icon shows.)
    unsafe { slot::<unsafe extern "system" fn(Obj, *const u16, i32) -> Hresult>(link.0, 17)(link.0, icon.as_ptr(), of.icon.1) };
    let props = query(&link, &IID_PROPERTY_STORE)?;
    let title = wz(OsStr::new(&of.title));
    let value = TextVariant { vt: VT_LPWSTR, reserved: [0; 3], text: title.as_ptr(), rest: 0 };
    // SAFETY: IPropertyStore::SetValue (slot 6) copies the value; the key, the variant and its
    // text outlive the call.
    checked(unsafe { slot::<unsafe extern "system" fn(Obj, *const PropertyKey, *const TextVariant) -> Hresult>(props.0, 6)(props.0, &TITLE, &value) })?;
    // SAFETY: IPropertyStore::Commit (slot 7).
    checked(unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(props.0, 7)(props.0) })?;
    Ok(link)
}

/// The arguments of the links the person took off the list, which the shell refuses back.
fn taken_off(removed: &Com) -> HashSet<String> {
    let mut n = 0u32;
    // SAFETY: IObjectArray::GetCount (slot 3) writes the count.
    unsafe { slot::<unsafe extern "system" fn(Obj, *mut u32) -> Hresult>(removed.0, 3)(removed.0, &mut n) };
    let mut out = HashSet::new();
    for i in 0..n {
        let mut p: Obj = null_mut();
        // SAFETY: IObjectArray::GetAt (slot 4) writes one reference or nothing.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *const Guid, *mut Obj) -> Hresult>(removed.0, 4)(removed.0, i, &IID_SHELL_LINK_W, &mut p) };
        let Ok(link) = Com::made(hr, p) else { continue };
        let mut text = [0u16; 2048];
        // SAFETY: IShellLinkW::GetArguments (slot 10) into a buffer of the length said.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut u16, i32) -> Hresult>(link.0, 10)(link.0, text.as_mut_ptr(), text.len() as i32) };
        if hr >= 0 {
            let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
            out.insert(folded(&text[..end]));
        }
    }
    out
}

fn add_category(list: &Com, exe: &[u16], c: &Category, skip: &mut HashSet<String>) -> Result<(), Hresult> {
    let rows = Com::create(&CLSID_OBJECT_COLLECTION, &IID_OBJECT_COLLECTION, true)?;
    let mut n = 0;
    for of in &c.links {
        if n >= c.most {
            break;
        }
        if of.argument.is_empty() || !skip.insert(folded(&as_argument(&of.argument))) {
            continue;
        }
        let Ok(link) = shell_link(exe, of) else { continue };
        // SAFETY: IObjectCollection::AddObject (slot 5) takes its own reference.
        if unsafe { slot::<unsafe extern "system" fn(Obj, Obj) -> Hresult>(rows.0, 5)(rows.0, link.0) } >= 0 {
            n += 1;
        }
    }
    if n == 0 {
        return Ok(());
    }
    let rows = query(&rows, &IID_OBJECT_ARRAY)?;
    let name = wz(OsStr::new(&c.name));
    // SAFETY: ICustomDestinationList::AppendCategory (slot 5): a NUL-terminated name and a live
    // array, both outliving the call.
    let mut hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const u16, Obj) -> Hresult>(list.0, 5)(list.0, name.as_ptr(), rows.0) };
    if hr == E_ACCESSDENIED {
        if !c.or_tasks {
            return Ok(());
        }
        // SAFETY: ICustomDestinationList::AddUserTasks (slot 7) with the same array.
        hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj) -> Hresult>(list.0, 7)(list.0, rows.0) };
    }
    checked(hr)
}

/// The list written: `exe`'s button shows `categories`, a link said twice once, the ones the
/// person took off left out. With no link at all the list is taken away. Writes the shell's own
/// files: call it off the frame thread, in an apartment, one at a time. Err: the HRESULT, the
/// list as it was.
pub fn write(exe: &OsStr, categories: &[Category]) -> Result<(), i32> {
    let list = Com::create(&CLSID_DESTINATION_LIST, &IID_CUSTOM_DESTINATION_LIST, true)?;
    if categories.iter().all(|c| c.links.is_empty()) {
        // SAFETY: ICustomDestinationList::DeleteList (slot 10); null: this program's own.
        return checked(unsafe { slot::<unsafe extern "system" fn(Obj, *const u16) -> Hresult>(list.0, 10)(list.0, core::ptr::null()) });
    }
    let mut slots = 0u32;
    let mut removed: Obj = null_mut();
    // SAFETY: ICustomDestinationList::BeginList (slot 4) writes the count and one reference.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut u32, *const Guid, *mut Obj) -> Hresult>(list.0, 4)(list.0, &mut slots, &IID_OBJECT_ARRAY, &mut removed) };
    let removed = Com::made(hr, removed)?;
    let mut skip = taken_off(&removed);
    let exe = wz(exe);
    let written = categories.iter().try_for_each(|c| add_category(&list, &exe, c, &mut skip)).and_then(|()| {
        // SAFETY: ICustomDestinationList::CommitList (slot 8).
        checked(unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(list.0, 8)(list.0) })
    });
    if written.is_err() {
        // SAFETY: ICustomDestinationList::AbortList (slot 11).
        unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(list.0, 11)(list.0) };
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_argument_keeps_its_last_backslashes() {
        let a = |s: &str| String::from_utf16_lossy(&as_argument(OsStr::new(s)));
        assert_eq!(a("D:\\a b"), "\"D:\\a b\"");
        assert_eq!(a("C:\\"), "\"C:\\\\\"");
    }

    #[test]
    fn a_link_is_made_with_its_title() {
        // (made, never put in a list: the person's own taskbar is not touched)
        let _com = crate::com::Apartment::new();
        let of = Link { argument: "D:\\music".into(), title: "music".into(), tip: "D:\\music".into(), icon: ("C:\\Windows\\System32\\shell32.dll".into(), 3) };
        assert!(shell_link(&wz(OsStr::new("C:\\Windows\\notepad.exe")), &of).is_ok());
    }
}
