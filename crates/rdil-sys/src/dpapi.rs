//! DPAPI (CryptProtectData / CryptUnprotectData): data sealed to the signed-in Windows
//! user (DIL's dil_secret.cpp, Windows half). `entropy` is the extra secret both sides pass.

use std::ffi::c_void;

#[repr(C)]
struct DataBlob {
    cb: u32,
    pb: *mut u8,
}

const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CryptProtectData(input: *const DataBlob, description: *const u16, entropy: *const DataBlob, reserved: *mut c_void, prompt: *mut c_void, flags: u32, out: *mut DataBlob) -> i32;
    fn CryptUnprotectData(input: *const DataBlob, description: *mut *mut u16, entropy: *const DataBlob, reserved: *mut c_void, prompt: *mut c_void, flags: u32, out: *mut DataBlob) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(p: *mut c_void) -> *mut c_void;
}

fn protect(sealing: bool, entropy: &[u8], input: &[u8]) -> Option<Vec<u8>> {
    let inb = DataBlob { cb: u32::try_from(input.len()).ok()?, pb: input.as_ptr().cast_mut() };
    let ent = DataBlob { cb: u32::try_from(entropy.len()).ok()?, pb: entropy.as_ptr().cast_mut() };
    let mut out = DataBlob { cb: 0, pb: std::ptr::null_mut() };
    let desc: Vec<u16> = "dil.secret\0".encode_utf16().collect();
    // SAFETY: the blobs point at slices that live through the call (DPAPI only reads them);
    // `out` is written by the call and freed below with LocalFree, as DPAPI asks
    let ok = unsafe {
        if sealing {
            CryptProtectData(&inb, desc.as_ptr(), &ent, std::ptr::null_mut(), std::ptr::null_mut(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&inb, std::ptr::null_mut(), &ent, std::ptr::null_mut(), std::ptr::null_mut(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        }
    };
    if ok == 0 || out.pb.is_null() {
        return None;
    }
    // SAFETY: DPAPI answered `cb` bytes at `pb`; they are copied, zeroed and freed
    unsafe {
        let v = std::slice::from_raw_parts(out.pb, out.cb as usize).to_vec();
        for i in 0..out.cb as usize {
            std::ptr::write_volatile(out.pb.add(i), 0);
        }
        LocalFree(out.pb.cast());
        Some(v)
    }
}

/// `plain` sealed to this Windows user, with `entropy` as additional entropy.
pub fn seal(entropy: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
    protect(true, entropy, plain)
}

/// The inverse; None when the blob is not this user's or the entropy differs.
pub fn open(entropy: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    protect(false, entropy, sealed)
}
