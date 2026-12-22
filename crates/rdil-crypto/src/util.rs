//! Random bytes, base64, and the hygiene helpers (DIL's dil_crypto_util.cpp).

/// `out` filled from the operating system's generator. False only when the platform
/// refused, which on a working system it does not.
pub fn random_fill(out: &mut [u8]) -> bool {
    rdil_sys::random::fill(out)
}

/// `n` bytes from the operating system's generator; empty when the platform refused.
pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n];
    if !random_fill(&mut out) {
        return Vec::new();
    }
    out
}

/// Zeros memory in a way the compiler may not remove.
pub fn wipe(p: &mut [u8]) {
    for b in p.iter_mut() {
        // SAFETY: a valid, aligned, exclusive reference to the byte
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// The same for words (round keys, hash states).
pub(crate) fn wipe_words<T: Copy + Default>(p: &mut [T]) {
    for w in p.iter_mut() {
        // SAFETY: as wipe()
        unsafe { std::ptr::write_volatile(w, T::default()) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Compares in time that depends only on the length. Different lengths are unequal.
pub fn equal(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b) {
        d |= x ^ y;
    }
    // (read through a black box, so the loop is not cut short)
    std::hint::black_box(d) == 0
}

const STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn encode(s: &[u8], alpha: &[u8; 64], pad: bool) -> String {
    let mut out = String::with_capacity(s.len().div_ceil(3) * 4);
    let a = |v: u32| alpha[(v & 63) as usize] as char;
    let (chunks, rest) = s.as_chunks::<3>();
    for c in chunks {
        let v = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
        out.extend([a(v >> 18), a(v >> 12), a(v >> 6), a(v)]);
    }
    match *rest {
        [x] => {
            let v = (x as u32) << 16;
            out.extend([a(v >> 18), a(v >> 12)]);
            if pad {
                out.push_str("==");
            }
        }
        [x, y] => {
            let v = (x as u32) << 16 | (y as u32) << 8;
            out.extend([a(v >> 18), a(v >> 12), a(v >> 6)]);
            if pad {
                out.push('=');
            }
        }
        _ => {}
    }
    out
}

fn value_of(ch: u8, url: bool) -> Option<u32> {
    Some(match ch {
        b'A'..=b'Z' => (ch - b'A') as u32,
        b'a'..=b'z' => (ch - b'a') as u32 + 26,
        b'0'..=b'9' => (ch - b'0') as u32 + 52,
        b'-' if url => 62,
        b'_' if url => 63,
        b'+' if !url => 62,
        b'/' if !url => 63,
        _ => return None,
    })
}

/// `url`: no padding allowed, no whitespace skipped. Otherwise '=' ends the data and '\r'
/// '\n' are skipped.
fn decode(text: &str, url: bool) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let (mut acc, mut bits, mut seen, mut done) = (0u32, 0u32, 0usize, false);
    for &ch in text.as_bytes() {
        if !url && (ch == b'\n' || ch == b'\r') {
            continue;
        }
        if !url && ch == b'=' {
            done = true;
            continue;
        }
        if done {
            return None; // data after padding
        }
        let v = value_of(ch, url)?;
        acc = (acc << 6) | v;
        bits += 6;
        seen += 1;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    if seen % 4 == 1 {
        return None; // one character cannot finish a byte
    }
    // Leftover bits must be zero, or the text is not one an encoder made.
    if bits > 0 && acc & ((1 << bits) - 1) != 0 {
        return None;
    }
    Some(out)
}

pub fn base64url_encode(bytes: &[u8]) -> String {
    encode(bytes, URL, false)
}

/// None on a character outside the alphabet or an impossible length.
pub fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    decode(text, true)
}

/// Standard base64 with padding (what GitHub's blob API speaks).
pub fn base64_encode(bytes: &[u8]) -> String {
    encode(bytes, STD, true)
}

/// The decoder skips '\n' and '\r', which GitHub puts every 60 characters.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    decode(text, false)
}
