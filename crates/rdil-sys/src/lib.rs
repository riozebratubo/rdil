// (a target with no operating system: the standard library is there, with a platform that
// does nothing behind it, and has to be asked for by name)
#![cfg_attr(target_os = "none", feature(restricted_std))]
//! rdil's FFI, written by hand (DECISIONS.md D6): no crates.io bindings.
//!
//! One module per platform API. Each declares only the calls rdil makes and wraps them in
//! safe functions, so the crates above never write `unsafe` for a system call. The calls
//! are unsafe by nature and are not listed in UNSAFE_LEDGER.md (its header says why);
//! every `unsafe` block here still says what makes the call sound.
//!
//! Modules grow with the stages that need them:
//!
//! - `time`: the machine's time zone, as DIL's dil_date.cpp reads it (the C runtime's
//!   localtime/mktime, Win32's time-zone calls), the CRT environment on Windows, and
//!   Android's system properties.
//! - `android`: JNI, NativeActivity's glue, EGL and the NDK's calls.
//! - `linux`: the dlopen loader, EGL, and the window systems' libraries.
//! - `icu` (Windows): Windows' own icu.dll, loaded when first needed, for named zones.

pub mod time;
/// What rdil-sysstats reads (R14h).
pub mod sysstats;
/// The system's master output volume (R14h, rdil-volume's platform half).
pub mod volume;

pub mod vulkan;

#[cfg(target_os = "android")]
pub mod android;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(windows)]
pub mod d3d11;

#[cfg(windows)]
pub mod dwrite;

pub mod egl_damage;
pub mod gl;

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[doc(hidden)]
pub mod apple_sel;

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub mod metal;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(windows)]
pub mod icu;

#[cfg(windows)]
pub mod wgl;

#[cfg(windows)]
pub mod wic;

#[cfg(windows)]
pub mod winhttp;

#[cfg(windows)]
pub mod netstatus;

#[cfg(any(windows, unix))]
pub mod sockets;

/// The system's random generator (R14d).
pub mod random;
/// The app's id, process-wide (R14d).
pub mod identity;
#[cfg(windows)]
pub mod dpapi;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod netlink;

#[cfg(windows)]
pub(crate) mod win32;

#[cfg(windows)]
pub mod win;

#[cfg(windows)]
pub mod wglwin;

#[cfg(windows)]
pub mod clipboard;

#[cfg(windows)]
pub mod com;

/// WinRT's raw ABI and the toasts (rdil-notify).
#[cfg(windows)]
pub mod winrt;
/// The Global System Media Transport Controls (R14h, rdil-nowplaying).
#[cfg(windows)]
pub mod media_session;
/// Bluetooth LE through WinRT (R14i, rdil-bt's Windows radio).
#[cfg(windows)]
pub mod ble;
/// The share UI for a desktop window (DataTransferManager; R18, SHARE).
#[cfg(windows)]
pub mod share;
/// A picture from the first camera, through Media Foundation (R18, CAMERA).
#[cfg(windows)]
pub mod camera;

/// Text drawn with GDI into a picture: what OCR tests read (R14i).
#[cfg(windows)]
pub mod gdi_text;

/// The audio devices' shared types (R14i).
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "linux"))]
pub mod audio_io;

/// WASAPI streams (R14i, rdil-audio's Windows backend).
#[cfg(windows)]
pub mod wasapi;

/// What rdil-process needs past std::process (R14h).
pub mod process;

/// What rdil-files asks of Windows past std (R14h).
#[cfg(windows)]
pub mod files;

/// A file manager's own engines past std: CopyFile2, deletes and attributes through an item's
/// own handle, listings with reparse tags, file ids, drives (D95, an app).
#[cfg(windows)]
pub mod fileops;

/// The same of Linux and macOS: renames, copies by the kernel, attributes, dates, users, volumes.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod unixfs;

/// What macOS' getattrlistbulk writes (`unixfs::BulkDir`): the bytes alone, for every
/// system's tests.
#[cfg(any(target_os = "macos", test))]
pub mod bulkdir;

/// Following a folder's changes: ReadDirectoryChangesW overlapped, completion ports, the
/// change journal, items by id (D95, an app's watch).
#[cfg(windows)]
pub mod dirwatch;

/// Windows Portable Devices: phones and cameras by MTP/PTP (D95, an app's MTP engine).
#[cfg(windows)]
pub mod wpd;

/// The shell's items: places by parsing name, their children, names, properties; arrays for a
/// verb or IFileOperation's delete; the Recycle Bin emptied (D95, an app).
#[cfg(windows)]
pub mod shellitem;

/// The menu of the program's taskbar button: links to it with an argument each.
#[cfg(windows)]
pub mod jumplist;

/// The shell's own context menu and Properties sheet, run on the calling thread (D95, an app).
#[cfg(windows)]
pub mod shellmenu;

/// The system's icons and thumbnails as pixels: item images, image-list icons, stock icons
/// (D95, an app).
#[cfg(windows)]
pub mod shellicons;

/// A data object of ours over a safe source (bytes and IStreams by format, SetData kept), and
/// marshaling it to another thread; the clipboard's OLE side (D95, an app's devclip).
#[cfg(windows)]
pub mod dataobj;

/// A thread in an OLE apartment running posted work (D95, an app's devclip).
#[cfg(windows)]
pub mod sta;

/// Drag and drop the shell's way: a held drag's data, the shell's drop target for a path, the
/// drag image helper, the shell's data object for items and SHDoDragDrop (D95, an app's dnd).
#[cfg(windows)]
pub mod shelldrop;

/// A notice window: volumes asked to eject, drives and phones arriving, the clipboard, the
/// Recycle Bin, WM_COPYDATA; and one instance's lock (D95, an app's ipc_proc).
#[cfg(windows)]
pub mod noticewin;

/// Task Scheduler and BITS (rdil-work, rdil-alarm).
#[cfg(windows)]
pub mod taskschd;

#[cfg(windows)]
pub mod shell;

#[cfg(windows)]
pub mod appbar;

/// Synthetic input, other programs' processes and windows, session and power (R19).
#[cfg(windows)]
pub mod deskctl;

/// The Start Menu, shortcuts, the Store's apps and their shell icons (R19).
#[cfg(windows)]
pub mod shellapps;

#[cfg(windows)]
pub mod dragdrop;

#[cfg(windows)]
pub mod uia;

#[cfg(windows)]
pub mod taskbar;

#[cfg(windows)]
pub mod tray;

#[cfg(windows)]
pub mod dylib;

/// `s`, the whole of it, as a decimal number; None when it is anything else (a hexadecimal
/// number and the words for infinity among them). The C library's strtod, which rounds
/// right on every system rdil runs on: std's own parser brings a table of 10 KB. The decimal
/// point is '.' whatever locale the process is in ([`whole_number`]).
pub fn parse_f64(s: &str) -> Option<f64> {
    unsafe extern "C" {
        fn strtod(s: *const core::ffi::c_char, end: *mut *mut core::ffi::c_char) -> f64;
    }
    // SAFETY: strtod's own signature; whole_number() gives it what it wants.
    whole_number(s, &|p, end| unsafe { strtod(p, end) })
}

/// ...as a float, rounded once.
pub fn parse_f32(s: &str) -> Option<f32> {
    unsafe extern "C" {
        fn strtof(s: *const core::ffi::c_char, end: *mut *mut core::ffi::c_char) -> f32;
    }
    // SAFETY: as in parse_f64().
    whole_number(s, &|p, end| f64::from(unsafe { strtof(p, end) })).map(|v| v as f32)
}

type Strto<'a> = &'a dyn Fn(*const core::ffi::c_char, *mut *mut core::ffi::c_char) -> f64;

fn whole_number(s: &str, strto: Strto<'_>) -> Option<f64> {
    let plain = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-')) && s.bytes().any(|b| b.is_ascii_digit());
    if !plain {
        return None;
    }
    // strtod follows LC_NUMERIC: under a locale with a decimal comma "1.5" stopped at the
    // point. Nothing in rdil sets such a locale; an app, or a library it loads, may.
    let text = match s.split_once('.').and_then(|(whole, rest)| Some((whole, odd_decimal_point()?, rest))) {
        Some((whole, point, rest)) => [whole.as_bytes(), &point, rest.as_bytes()].concat(),
        None => s.as_bytes().to_vec(),
    };
    let c = std::ffi::CString::new(text).ok()?;
    let mut end = core::ptr::null_mut();
    let v = strto(c.as_ptr(), &mut end);
    // (a NUL-terminated string that outlives the call; `end` is set into it)
    (end.addr() - c.as_ptr().addr() == c.as_bytes().len()).then_some(v)
}

/// The C locale's decimal point when it is not ".", else None.
fn odd_decimal_point() -> Option<Vec<u8>> {
    unsafe extern "C" {
        // (a struct lconv, whose first field is `char* decimal_point` in every C library)
        fn localeconv() -> *const *const core::ffi::c_char;
    }
    // SAFETY: localeconv() answers the C library's own struct, or null; its first field is a
    // NUL-terminated string, copied before anything else is called.
    let point = unsafe {
        let lc = localeconv();
        if lc.is_null() || (*lc).is_null() {
            return None;
        }
        core::ffi::CStr::from_ptr(*lc).to_bytes()
    };
    (!point.is_empty() && point != b".").then(|| point.to_vec())
}

/// The processors that are on.
pub fn cpu_count() -> usize {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        unsafe extern "C" {
            fn sysconf(name: core::ffi::c_int) -> core::ffi::c_long;
        }
        // _SC_NPROCESSORS_ONLN, as each C library numbers it
        const ONLINE: core::ffi::c_int = if cfg!(target_os = "android") { 97 } else { 84 };
        // SAFETY: a number comes back; -1 for a name it does not know.
        (unsafe { sysconf(ONLINE) }).max(1) as usize
    }
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    }
}

/// A function of a system DLL, loaded (from System32 only) when first asked; None when
/// Windows has none of that name.
#[cfg(windows)]
pub(crate) fn win32_proc(dll: &str, name: &core::ffi::CStr) -> Option<*mut core::ffi::c_void> {
    let w: Vec<u16> = dll.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated name loaded from System32, and a NUL-terminated symbol.
    unsafe {
        let m = win32::LoadLibraryExW(w.as_ptr(), core::ptr::null_mut(), win32::LOAD_LIBRARY_SEARCH_SYSTEM32);
        if m.is_null() {
            return None;
        }
        let p = win32::GetProcAddress(m, name.as_ptr());
        if p.is_null() { None } else { Some(p) }
    }
}

#[cfg(test)]
mod number_tests {
    #[test]
    fn as_std_reads_them() {
        for s in ["0", "-0", "1.5", ".5", "5.", "+7", "1e3", "1E-3", "-2.5e+10", "0.1", "179769313486231570000000000000000000000", "1e400", "4.9e-324", "2.2250738585072011e-308", "123456789012345678901234567890", "9007199254740993", "", ".", "e5", "1e", "1.2.3", "--1", "0x10", "inf", "nan", " 1", "1 ", "1,5"] {
            let want = s.parse::<f64>().ok().filter(|v| v.is_finite() || s == "1e400");
            assert_eq!(super::parse_f64(s).map(f64::to_bits), want.map(f64::to_bits), "{s:?}");
            let want = s.parse::<f32>().ok().filter(|v| v.is_finite() || (s.parse::<f64>().is_ok() && s.contains(|c: char| c.is_ascii_digit())));
            assert_eq!(super::parse_f32(s).map(f32::to_bits), want.map(f32::to_bits), "{s:?} as a float");
        }
    }
}
