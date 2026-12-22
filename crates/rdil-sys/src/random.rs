//! The operating system's random generator (DIL's dil::crypto::random_bytes): BCryptGenRandom
//! on Windows, arc4random_buf on Android and Apple, getrandom(2) then /dev/urandom on Linux.

/// Fills `out` from the system's generator; false only when the platform refused, which
/// on a working system it does not.
pub fn fill(out: &mut [u8]) -> bool {
    if out.is_empty() {
        return true;
    }
    imp(out)
}

#[cfg(windows)]
fn imp(out: &mut [u8]) -> bool {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(alg: *mut std::ffi::c_void, buf: *mut u8, len: u32, flags: u32) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    for chunk in out.chunks_mut(0x4000_0000) {
        // SAFETY: the buffer is `chunk.len()` writable bytes; no algorithm handle with the
        // system-preferred flag
        if unsafe { BCryptGenRandom(std::ptr::null_mut(), chunk.as_mut_ptr(), chunk.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) } != 0 {
            return false;
        }
    }
    true
}

#[cfg(any(target_os = "android", target_vendor = "apple"))]
fn imp(out: &mut [u8]) -> bool {
    unsafe extern "C" {
        fn arc4random_buf(buf: *mut std::ffi::c_void, n: usize);
    }
    // SAFETY: the buffer is `out.len()` writable bytes
    unsafe { arc4random_buf(out.as_mut_ptr().cast(), out.len()) };
    true
}

#[cfg(all(unix, not(any(target_os = "android", target_vendor = "apple"))))]
fn imp(out: &mut [u8]) -> bool {
    unsafe extern "C" {
        fn getrandom(buf: *mut std::ffi::c_void, n: usize, flags: u32) -> isize;
    }
    let mut got = 0;
    while got < out.len() {
        // SAFETY: the rest of the buffer is writable
        let r = unsafe { getrandom(out[got..].as_mut_ptr().cast(), out.len() - got, 0) };
        if r < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        got += r as usize;
    }
    if got == out.len() {
        return true;
    }
    // no getrandom (an old kernel, or a seccomp filter): the device
    use std::io::Read;
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut out[got..])).is_ok()
}

#[cfg(not(any(windows, unix)))]
fn imp(_out: &mut [u8]) -> bool {
    false
}
