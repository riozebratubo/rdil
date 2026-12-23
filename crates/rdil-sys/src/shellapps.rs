//! The shell's view of installed programs (Windows): the Start Menu folders, what a
//! shortcut points at, the packaged (Store) applications in the Apps folder, and the icon
//! the shell shows for any of them. Safe wrappers for apps that list what can be launched
//! (an app's App Launcher plugin, R19). A thread calling these holds a
//! [`crate::com::Apartment`].

use crate::com::{Com, Guid, Obj, slot, take_co_string};
use crate::win::{narrow, wide};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::path::{Path, PathBuf};

const CLSID_SHELL_LINK: Guid = Guid(0x0002_1401, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_SHELL_LINK_W: Guid = Guid(0x0002_14F9, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_PERSIST_FILE: Guid = Guid(0x0000_010B, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_SHELL_ITEM: Guid = Guid(0x4382_6D1E, 0xE718, 0x42EE, [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE]);
const IID_ENUM_SHELL_ITEMS: Guid = Guid(0x7062_9033, 0xE363, 0x4A28, [0xA5, 0x67, 0x0D, 0xB7, 0x80, 0x06, 0xE6, 0xD7]);
const IID_SHELL_ITEM_IMAGE_FACTORY: Guid = Guid(0xBCC1_8B79, 0xBA16, 0x442F, [0x80, 0xC4, 0x8A, 0x59, 0xC3, 0x0C, 0x46, 0x3B]);
const BHID_ENUM_ITEMS: Guid = Guid(0x94F6_0519, 0x2850, 0x4924, [0xAA, 0x5A, 0xD1, 0x5E, 0x84, 0x86, 0x80, 0x39]);
const FOLDERID_APPS_FOLDER: Guid = Guid(0x1E87_508D, 0x89C2, 0x42F0, [0x8A, 0x7E, 0x64, 0x5A, 0x0F, 0x50, 0xCA, 0x58]);
const FOLDERID_PROGRAMS: Guid = Guid(0xA77F_5D77, 0x2E2B, 0x44C3, [0xA6, 0xA2, 0xAB, 0xA6, 0x01, 0x05, 0x4A, 0x51]);
const FOLDERID_COMMON_PROGRAMS: Guid = Guid(0x0139_D44E, 0x6AFE, 0x49F2, [0x86, 0x90, 0x3D, 0xAF, 0xCA, 0xE6, 0xFF, 0xB8]);
const FOLDERID_ROAMING_APP_DATA: Guid = Guid(0x3EB6_85DB, 0x65F9, 0x4CF6, [0xA0, 0x3A, 0xE3, 0xEF, 0x65, 0x72, 0x9F, 0x3D]);
const KF_FLAG_CREATE: u32 = 0x8000;
const FOLDERID_DESKTOP: Guid = Guid(0xB4BF_CC3A, 0xDB2C, 0x424C, [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41]);
const FOLDERID_DOCUMENTS: Guid = Guid(0xFDD3_9AD0, 0x238F, 0x46AF, [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7]);
const FOLDERID_DOWNLOADS: Guid = Guid(0x374D_E290, 0x123F, 0x4565, [0x91, 0x64, 0x39, 0xC4, 0x92, 0x5E, 0x46, 0x7B]);
const FOLDERID_PICTURES: Guid = Guid(0x33E2_8130, 0x4E1E, 0x4676, [0x83, 0x5A, 0x98, 0x39, 0x5C, 0x3B, 0xC3, 0xBB]);
const FOLDERID_MUSIC: Guid = Guid(0x4BD8_D571, 0x6D19, 0x48D3, [0xBE, 0x97, 0x42, 0x22, 0x20, 0x08, 0x0E, 0x43]);
const FOLDERID_VIDEOS: Guid = Guid(0x1898_9B1D, 0x99B5, 0x455B, [0x84, 0x1C, 0xAB, 0x7C, 0x74, 0xE4, 0xDD, 0xFC]);
const FOLDERID_PROFILE: Guid = Guid(0x5E6C_858F, 0x0E22, 0x4760, [0x9A, 0xFE, 0xEA, 0x33, 0x17, 0xB6, 0x71, 0x73]);

const KF_FLAG_DONT_VERIFY: u32 = 0x4000;
const SLGP_RAWPATH: u32 = 0x4;
const STGM_READ: u32 = 0;
const SIGDN_NORMALDISPLAY: i32 = 0;
const SIGDN_PARENTRELATIVEPARSING: i32 = 0x8001_8001_u32 as i32;
const SIIGBF_BIGGERSIZEOK: i32 = 0x1;
const SIIGBF_ICONONLY: i32 = 0x4;
const S_OK: i32 = 0;

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    xppm: i32,
    yppm: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct Bitmap {
    kind: i32,
    width: i32,
    height: i32,
    width_bytes: i32,
    planes: u16,
    bits_pixel: u16,
    bits: *mut c_void,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: *mut c_void, path: *mut *mut u16) -> i32;
    fn SHGetKnownFolderItem(id: *const Guid, flags: u32, token: *mut c_void, iid: *const Guid, out: *mut Obj) -> i32;
    fn SHCreateItemFromParsingName(name: *const u16, bc: *mut c_void, iid: *const Guid, out: *mut Obj) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetObjectW(h: *mut c_void, size: i32, out: *mut c_void) -> i32;
    fn GetDIBits(dc: *mut c_void, bmp: *mut c_void, start: u32, lines: u32, bits: *mut c_void, info: *mut c_void, usage: u32) -> i32;
    fn DeleteObject(h: *mut c_void) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDC(h: *mut c_void) -> *mut c_void;
    fn ReleaseDC(h: *mut c_void, dc: *mut c_void) -> i32;
}

/// Which per-user or all-users folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownFolder {
    /// the user's Start Menu programs
    Programs,
    /// the all-users Start Menu programs
    CommonPrograms,
    /// %APPDATA% (made when missing)
    RoamingAppData,
    /// the user's own folders (a file explorer's usual pins)
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
    /// the user's own folder (C:\Users\name)
    Profile,
}

/// A known folder's path; None when the shell has none.
pub fn known_folder(which: KnownFolder) -> Option<PathBuf> {
    let (id, flags) = match which {
        KnownFolder::Programs => (FOLDERID_PROGRAMS, KF_FLAG_DONT_VERIFY),
        KnownFolder::CommonPrograms => (FOLDERID_COMMON_PROGRAMS, KF_FLAG_DONT_VERIFY),
        KnownFolder::RoamingAppData => (FOLDERID_ROAMING_APP_DATA, KF_FLAG_CREATE),
        KnownFolder::Desktop => (FOLDERID_DESKTOP, KF_FLAG_DONT_VERIFY),
        KnownFolder::Documents => (FOLDERID_DOCUMENTS, KF_FLAG_DONT_VERIFY),
        KnownFolder::Downloads => (FOLDERID_DOWNLOADS, KF_FLAG_DONT_VERIFY),
        KnownFolder::Pictures => (FOLDERID_PICTURES, KF_FLAG_DONT_VERIFY),
        KnownFolder::Music => (FOLDERID_MUSIC, KF_FLAG_DONT_VERIFY),
        KnownFolder::Videos => (FOLDERID_VIDEOS, KF_FLAG_DONT_VERIFY),
        KnownFolder::Profile => (FOLDERID_PROFILE, 0),
    };
    let mut p: *mut u16 = null_mut();
    // SAFETY: the shell writes a CoTaskMem string or nothing; taken and freed once.
    let hr = unsafe { SHGetKnownFolderPath(&id, flags, null_mut(), &mut p) };
    // SAFETY: as above (null on failure is fine)
    let s = unsafe { take_co_string(p) };
    (hr >= 0 && !s.is_empty()).then(|| PathBuf::from(s))
}

/// What a .lnk points at, environment variables expanded; None when it cannot be read or
/// points at no file (a shortcut to a shell object).
pub fn shortcut_target(link: &Path) -> Option<String> {
    shortcut_target_of(link, false)
}

/// As [`shortcut_target`], and a target that is no longer there (moved or renamed since the
/// shortcut was made) is found again as the shell finds it: link tracking, then a short
/// search, a second at most, with no box and the shortcut left unwritten.
pub fn shortcut_target_found(link: &Path) -> Option<String> {
    shortcut_target_of(link, true)
}

fn shortcut_target_of(link: &Path, find_moved: bool) -> Option<String> {
    let shell_link = Com::create(&CLSID_SHELL_LINK, &IID_SHELL_LINK_W, true).ok()?;
    let mut file: Obj = null_mut();
    // SAFETY: IUnknown::QueryInterface (slot 0) on a live object.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> i32>(shell_link.0, 0)(shell_link.0, &IID_PERSIST_FILE, &mut file) };
    let file = Com::made(hr, file).ok()?;
    let path = wide(&link.to_string_lossy());
    // SAFETY: IPersistFile::Load (slot 5) with a NUL-terminated path that outlives the call.
    if unsafe { slot::<unsafe extern "system" fn(Obj, *const u16, u32) -> i32>(file.0, 5)(file.0, path.as_ptr(), STGM_READ) } < 0 {
        return None;
    }
    let mut raw = vec![0u16; 1024];
    // SAFETY: IShellLinkW::GetPath (slot 3) into a buffer of the length said; no find data.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut u16, i32, *mut c_void, u32) -> i32>(shell_link.0, 3)(shell_link.0, raw.as_mut_ptr(), raw.len() as i32, null_mut(), SLGP_RAWPATH) };
    let target = narrow(&raw);
    if hr < 0 || target.is_empty() {
        return None;
    }
    let target = crate::deskctl::expand_environment(&target);
    if find_moved && !Path::new(&target).exists() {
        // SLR_NO_UI | SLR_NOUPDATE, the time allowed (ms) in the high word
        const FLAGS: u32 = 0x1 | 0x8 | (1000 << 16);
        // SAFETY: IShellLinkW::Resolve (slot 19) with no owner window: SLR_NO_UI shows none.
        let found = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void, u32) -> i32>(shell_link.0, 19)(shell_link.0, null_mut(), FLAGS) } >= 0;
        if found {
            let mut again = vec![0u16; 1024];
            // SAFETY: IShellLinkW::GetPath (slot 3), as above.
            let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut u16, i32, *mut c_void, u32) -> i32>(shell_link.0, 3)(shell_link.0, again.as_mut_ptr(), again.len() as i32, null_mut(), SLGP_RAWPATH) };
            let moved = narrow(&again);
            if hr >= 0 && !moved.is_empty() {
                return Some(crate::deskctl::expand_environment(&moved));
            }
        }
    }
    Some(target)
}

/// The packaged (Store) applications of the Apps folder: (display name, the id after
/// `shell:AppsFolder\`, an AUMID with its '!'). Only those: the folder also lists the Start
/// Menu's shortcuts, which are read from their own folders.
pub fn packaged_apps(max: usize) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut folder: Obj = null_mut();
    // SAFETY: the shell writes one IShellItem reference or nothing.
    let hr = unsafe { SHGetKnownFolderItem(&FOLDERID_APPS_FOLDER, KF_FLAG_DONT_VERIFY, null_mut(), &IID_SHELL_ITEM, &mut folder) };
    let Ok(folder) = Com::made(hr, folder) else { return out };
    let mut items: Obj = null_mut();
    // SAFETY: IShellItem::BindToHandler (slot 3): no bind context, an enumerator asked for.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void, *const Guid, *const Guid, *mut Obj) -> i32>(folder.0, 3)(folder.0, null_mut(), &BHID_ENUM_ITEMS, &IID_ENUM_SHELL_ITEMS, &mut items) };
    let Ok(items) = Com::made(hr, items) else { return out };
    while out.len() < max {
        let mut raw: Obj = null_mut();
        // SAFETY: IEnumShellItems::Next (slot 3), one item; its reference is ours when S_OK.
        if unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut Obj, *mut u32) -> i32>(items.0, 3)(items.0, 1, &mut raw, null_mut()) } != S_OK || raw.is_null() {
            break;
        }
        let item = Com(raw);
        let name = |sigdn: i32| {
            let mut p: *mut u16 = null_mut();
            // SAFETY: IShellItem::GetDisplayName (slot 5) writes a CoTaskMem string or nothing,
            // taken and freed once.
            unsafe {
                let hr = slot::<unsafe extern "system" fn(Obj, i32, *mut *mut u16) -> i32>(item.0, 5)(item.0, sigdn, &mut p);
                let s = take_co_string(p);
                (hr >= 0).then_some(s)
            }
        };
        if let (Some(display), Some(id)) = (name(SIGDN_NORMALDISPLAY), name(SIGDN_PARENTRELATIVEPARSING))
            && id.contains('!')
            && !display.is_empty()
        {
            out.push((display, id));
        }
    }
    out
}

/// The icon the shell shows for a path, a shortcut or a `shell:AppsFolder\...` id, as
/// straight-alpha RGBA rows top first: (pixels, width, height). None when there is none.
pub fn shell_icon_rgba(target: &str, size: i32) -> Option<(Vec<u8>, i32, i32)> {
    if target.is_empty() || size <= 0 {
        return None;
    }
    let name = wide(target);
    let mut factory: Obj = null_mut();
    // SAFETY: the shell writes one IShellItemImageFactory reference or nothing.
    let hr = unsafe { SHCreateItemFromParsingName(name.as_ptr(), null_mut(), &IID_SHELL_ITEM_IMAGE_FACTORY, &mut factory) };
    let factory = Com::made(hr, factory).ok()?;
    let mut bitmap: *mut c_void = null_mut();
    let wanted = (size as u32 as u64) | ((size as u32 as u64) << 32);
    // SAFETY: IShellItemImageFactory::GetImage (slot 3): SIZE by value (two i32 packed in a
    // u64), the flags, an HBITMAP written or not; deleted below.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u64, i32, *mut *mut c_void) -> i32>(factory.0, 3)(factory.0, wanted, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK, &mut bitmap) };
    if hr < 0 || bitmap.is_null() {
        return None;
    }
    let pixels = bitmap_rgba(bitmap);
    // SAFETY: the bitmap GetImage handed over, deleted once.
    unsafe { DeleteObject(bitmap) };
    pixels
}

/// A 32-bit DIB section's pixels (premultiplied BGRA, as GetImage gives) as straight RGBA.
fn bitmap_rgba(bitmap: *mut c_void) -> Option<(Vec<u8>, i32, i32)> {
    let mut info = Bitmap { kind: 0, width: 0, height: 0, width_bytes: 0, planes: 0, bits_pixel: 0, bits: null_mut() };
    // SAFETY: a BITMAP of its own size filled for a live HBITMAP.
    if unsafe { GetObjectW(bitmap, core::mem::size_of::<Bitmap>() as i32, &mut info as *mut Bitmap as *mut c_void) } == 0 {
        return None;
    }
    let (w, h) = (info.width, info.height.abs());
    if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
        return None;
    }
    let mut header = BitmapInfoHeader { size: core::mem::size_of::<BitmapInfoHeader>() as u32, width: w, height: -h, planes: 1, bit_count: 32, compression: 0, size_image: 0, xppm: 0, yppm: 0, clr_used: 0, clr_important: 0 };
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    // SAFETY: the screen's DC lent for the call; GetDIBits fills `h` top-down rows of 32-bit
    // pixels, exactly the buffer's size.
    let got = unsafe {
        let dc = GetDC(null_mut());
        let n = GetDIBits(dc, bitmap, 0, h as u32, bgra.as_mut_ptr() as *mut c_void, &mut header as *mut BitmapInfoHeader as *mut c_void, 0);
        ReleaseDC(null_mut(), dc);
        n
    };
    if got != h {
        return None;
    }
    let any_alpha = bgra.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
    for p in bgra.as_chunks_mut::<4>().0 {
        let (b, g, r, a) = (p[0], p[1], p[2], if any_alpha { p[3] } else { 255 });
        // un-premultiplied: the PNG an icon becomes is straight alpha
        let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
        p.copy_from_slice(&[un(r), un(g), un(b), a]);
    }
    Some((bgra, w, h))
}
