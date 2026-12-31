//! The disk under a volume, as Disk Arbitration and the I/O registry know it.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::cf::{self, CFDictionaryRef, CFStringRef, CFTypeRef, Cf};
use core::ffi::{CStr, c_char, c_void};
use core::ptr::null;
use std::ffi::CString;

#[link(name = "DiskArbitration", kind = "framework")]
unsafe extern "C" {
    static kDADiskDescriptionMediaRemovableKey: CFStringRef;
    static kDADiskDescriptionMediaEjectableKey: CFStringRef;
    static kDADiskDescriptionDeviceInternalKey: CFStringRef;
    fn DASessionCreate(alloc: *const c_void) -> CFTypeRef;
    fn DADiskCreateFromBSDName(alloc: *const c_void, session: CFTypeRef, name: *const c_char) -> CFTypeRef;
    fn DADiskCopyDescription(disk: CFTypeRef) -> CFDictionaryRef;
    fn DADiskCopyWholeDisk(disk: CFTypeRef) -> CFTypeRef;
    fn DADiskGetBSDName(disk: CFTypeRef) -> *const c_char;
    fn DADiskCopyIOMedia(disk: CFTypeRef) -> u32;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IORegistryEntrySearchCFProperty(entry: u32, plane: *const c_char, key: CFStringRef, alloc: *const c_void, options: u32) -> CFTypeRef;
    fn IOObjectRelease(o: u32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFGetTypeID(v: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(v: CFTypeRef) -> u8;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Medium {
    SolidState,
    Turning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disk {
    /// the whole disk's name ("disk3"): the volumes of one APFS container share it
    pub whole: String,
    /// taken out or ejected, or outside the computer
    pub removable: bool,
    /// None: its driver does not say
    pub medium: Option<Medium>,
}

/// The disk of the device `name` ("disk3s1", with no "/dev/"). None: there is none.
pub fn disk(name: &str) -> Option<Disk> {
    let name = CString::new(name).ok()?;
    let session = Cf(unsafe { DASessionCreate(null()) });
    if session.is_null() {
        return None;
    }
    let disk = Cf(unsafe { DADiskCreateFromBSDName(null(), session.0, name.as_ptr()) });
    if disk.is_null() {
        return None;
    }
    let parent = Cf(unsafe { DADiskCopyWholeDisk(disk.0) });
    let whole = if parent.is_null() { null() } else { unsafe { DADiskGetBSDName(parent.0) } };
    if whole.is_null() {
        return None;
    }
    // SAFETY: a NUL-terminated name kept by the whole disk's object, released after this.
    let whole = unsafe { CStr::from_ptr(whole) }.to_string_lossy().into_owned();
    Some(Disk { whole, removable: removable(disk.0), medium: medium(disk.0) })
}

fn removable(disk: CFTypeRef) -> bool {
    let facts = Cf(unsafe { DADiskCopyDescription(disk) });
    let flag = |key: CFStringRef| {
        let v = cf::dict_get(facts.0, key).filter(|&v| unsafe { CFGetTypeID(v) == CFBooleanGetTypeID() })?;
        Some(unsafe { CFBooleanGetValue(v) } != 0)
    };
    unsafe {
        flag(kDADiskDescriptionMediaRemovableKey) == Some(true)
            || flag(kDADiskDescriptionMediaEjectableKey) == Some(true)
            || flag(kDADiskDescriptionDeviceInternalKey) == Some(false)
    }
}

/// Said by the storage driver, somewhere above the volume in the registry (through a container
/// and its physical store, for APFS).
fn medium(disk: CFTypeRef) -> Option<Medium> {
    const RECURSIVELY_PARENTS: u32 = 1 | 2;
    let media = unsafe { DADiskCopyIOMedia(disk) };
    if media == 0 {
        return None;
    }
    let key = cf::cf_string("Device Characteristics");
    let traits = Cf(unsafe { IORegistryEntrySearchCFProperty(media, c"IOService".as_ptr(), key.0, null(), RECURSIVELY_PARENTS) });
    unsafe { IOObjectRelease(media) };
    if traits.is_null() || unsafe { CFGetTypeID(traits.0) != CFDictionaryGetTypeID() } {
        return None;
    }
    let kind = cf::dict_get(traits.0, cf::cf_string("Medium Type").0).filter(|&v| unsafe { CFGetTypeID(v) == CFStringGetTypeID() })?;
    match cf::string_of(kind).as_str() {
        "Solid State" => Some(Medium::SolidState),
        "Rotational" => Some(Medium::Turning),
        _ => None,
    }
}
