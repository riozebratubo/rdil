//! AES-256 and GCM, NIST SP 800-38D (DIL's dil_crypto_aes.cpp).
//!
//! AES runs on the CPU's instructions where it has them -- AES-NI on x86, the ARMv8
//! Cryptography Extensions on arm64 -- and otherwise in software. The software path has no
//! tables: the S-box is computed (inverse in GF(2^8) as x^254, then the affine map) with
//! masks instead of branches, so neither its time nor the memory it touches depends on the
//! data. GHASH is constant-time everywhere: 64x64 carry-less multiplication out of integer
//! multiplies with holes between the bits (BearSSL's ghash_ctmul64).

use crate::util::{equal, wipe, wipe_words};
use std::sync::atomic::{AtomicBool, Ordering};

pub const KEY_SIZE: usize = 32;
pub const GCM_NONCE_SIZE: usize = 12;
pub const GCM_TAG_SIZE: usize = 16;

// ---- the software S-box ----

#[inline(always)]
fn ct_mask(bit: u8) -> u8 {
    0u8.wrapping_sub(bit & 1)
}

#[inline(always)]
fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        p ^= ct_mask(b) & a;
        let hi = a >> 7;
        a = (a << 1) ^ (ct_mask(hi) & 0x1b);
        b >>= 1;
    }
    p
}

fn sbox(x: u8) -> u8 {
    // x^254 = x^(2+4+8+16+32+64+128); 0 maps to 0, as AES wants
    let x2 = gmul(x, x);
    let x4 = gmul(x2, x2);
    let x8 = gmul(x4, x4);
    let x16 = gmul(x8, x8);
    let x32 = gmul(x16, x16);
    let x64 = gmul(x32, x32);
    let x128 = gmul(x64, x64);
    let mut inv = gmul(x2, x4);
    for v in [x8, x16, x32, x64, x128] {
        inv = gmul(inv, v);
    }
    inv ^ inv.rotate_left(1) ^ inv.rotate_left(2) ^ inv.rotate_left(3) ^ inv.rotate_left(4) ^ 0x63
}

#[inline(always)]
fn xtime(x: u8) -> u8 {
    (x << 1) ^ (ct_mask(x >> 7) & 0x1b)
}

// ---- the CPU's instructions ----

static FORCE_SOFTWARE: AtomicBool = AtomicBool::new(false);

fn probe_hw() -> bool {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        std::is_x86_feature_detected!("aes") && std::is_x86_feature_detected!("sse2")
    }
    #[cfg(target_arch = "aarch64")]
    {
        std::arch::is_aarch64_feature_detected!("aes")
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64")))]
    {
        false
    }
}

fn hw() -> bool {
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(probe_hw) && !FORCE_SOFTWARE.load(Ordering::Relaxed)
}

/// Whether AES runs on the CPU's own instructions here (for tests and logs).
pub fn aes_hardware() -> bool {
    hw()
}

/// Tests only: AES in software even where the CPU has the instructions. Set it before
/// anything else seals or opens.
pub fn aes_force_software(on: bool) {
    FORCE_SOFTWARE.store(on, Ordering::Relaxed);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "aes,sse2")]
unsafe fn encrypt_hw(rk: &[u8; 240], input: &[u8; 16], out: &mut [u8; 16]) {
    use std::arch::x86_64::*;
    // SAFETY: (the whole body) unaligned loads and stores of 16 bytes from arrays at least
    // that long; the caller checked the CPU has AES-NI
    unsafe {
        let key = |r: usize| _mm_loadu_si128(rk.as_ptr().add(16 * r).cast());
        let mut s = _mm_loadu_si128(input.as_ptr().cast());
        s = _mm_xor_si128(s, key(0));
        for r in 1..14 {
            s = _mm_aesenc_si128(s, key(r));
        }
        s = _mm_aesenclast_si128(s, key(14));
        _mm_storeu_si128(out.as_mut_ptr().cast(), s);
    }
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "aes")]
unsafe fn encrypt_hw(rk: &[u8; 240], input: &[u8; 16], out: &mut [u8; 16]) {
    use std::arch::aarch64::*;
    // SAFETY: (the whole body) 16-byte loads and stores within the arrays; the caller
    // checked the CPU has the Cryptography Extensions
    unsafe {
        let key = |r: usize| vld1q_u8(rk.as_ptr().add(16 * r));
        let mut s = vld1q_u8(input.as_ptr());
        for r in 0..13 {
            s = vaesmcq_u8(vaeseq_u8(s, key(r)));
        }
        s = vaeseq_u8(s, key(13));
        s = veorq_u8(s, key(14));
        vst1q_u8(out.as_mut_ptr(), s);
    }
}

// ---- AES-256 ----

struct Aes256 {
    /// 15 round keys, FIPS 197 byte order
    rk: [u8; 240],
    /// (read only where there are instructions to run)
    #[cfg_attr(not(any(target_arch = "x86_64", target_arch = "aarch64")), allow(dead_code))]
    use_hw: bool,
}

impl Aes256 {
    fn new(key: &[u8; 32]) -> Aes256 {
        let mut rk = [0u8; 240];
        rk[..32].copy_from_slice(key);
        let mut rcon = 1u8;
        for i in 8..60 {
            let mut t: [u8; 4] = rk[4 * (i - 1)..4 * i].try_into().expect("4 bytes");
            if i % 8 == 0 {
                let t0 = t[0];
                t[0] = sbox(t[1]) ^ rcon;
                t[1] = sbox(t[2]);
                t[2] = sbox(t[3]);
                t[3] = sbox(t0);
                rcon = xtime(rcon);
            } else if i % 8 == 4 {
                for b in &mut t {
                    *b = sbox(*b);
                }
            }
            for j in 0..4 {
                rk[4 * i + j] = rk[4 * (i - 8) + j] ^ t[j];
            }
        }
        Aes256 { rk, use_hw: hw() }
    }

    fn encrypt(&self, input: &[u8; 16], out: &mut [u8; 16]) {
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        if self.use_hw {
            // SAFETY: use_hw is only true when the CPU was found to have the instructions
            unsafe { encrypt_hw(&self.rk, input, out) };
            return;
        }
        let rk = &self.rk;
        let mut s = [0u8; 16];
        for i in 0..16 {
            s[i] = input[i] ^ rk[i];
        }
        for r in 1..=14 {
            let mut t = [0u8; 16];
            // SubBytes and ShiftRows: byte (row, col) is s[row + 4 col]
            for c in 0..4 {
                for row in 0..4 {
                    t[row + 4 * c] = sbox(s[row + 4 * ((c + row) & 3)]);
                }
            }
            if r < 14 {
                for c in 0..4 {
                    let a = &mut t[4 * c..4 * c + 4];
                    let (a0, a1, a2, a3) = (a[0], a[1], a[2], a[3]);
                    let x = a0 ^ a1 ^ a2 ^ a3;
                    a[0] = a0 ^ x ^ xtime(a0 ^ a1);
                    a[1] = a1 ^ x ^ xtime(a1 ^ a2);
                    a[2] = a2 ^ x ^ xtime(a2 ^ a3);
                    a[3] = a3 ^ x ^ xtime(a3 ^ a0);
                }
            }
            for i in 0..16 {
                s[i] = t[i] ^ rk[16 * r + i];
            }
            wipe(&mut t);
        }
        *out = s;
        wipe(&mut s);
    }
}

impl Drop for Aes256 {
    fn drop(&mut self) {
        wipe(&mut self.rk);
    }
}

// ---- GHASH ----

fn bmul64(x: u64, y: u64) -> u64 {
    const M0: u64 = 0x1111111111111111;
    const M1: u64 = 0x2222222222222222;
    const M2: u64 = 0x4444444444444444;
    const M3: u64 = 0x8888888888888888;
    let (x0, x1, x2, x3) = (x & M0, x & M1, x & M2, x & M3);
    let (y0, y1, y2, y3) = (y & M0, y & M1, y & M2, y & M3);
    let m = u64::wrapping_mul;
    let z0 = m(x0, y0) ^ m(x1, y3) ^ m(x2, y2) ^ m(x3, y1);
    let z1 = m(x0, y1) ^ m(x1, y0) ^ m(x2, y3) ^ m(x3, y2);
    let z2 = m(x0, y2) ^ m(x1, y1) ^ m(x2, y0) ^ m(x3, y3);
    let z3 = m(x0, y3) ^ m(x1, y2) ^ m(x2, y1) ^ m(x3, y0);
    (z0 & M0) | (z1 & M1) | (z2 & M2) | (z3 & M3)
}

struct Ghash {
    y0: u64,
    y1: u64,
    h0: u64,
    h1: u64,
    h2: u64,
    h0r: u64,
    h1r: u64,
    h2r: u64,
}

impl Ghash {
    fn new(h: &[u8; 16]) -> Ghash {
        let h1 = u64::from_be_bytes(h[..8].try_into().expect("8 bytes"));
        let h0 = u64::from_be_bytes(h[8..].try_into().expect("8 bytes"));
        let (h0r, h1r) = (h0.reverse_bits(), h1.reverse_bits());
        Ghash { y0: 0, y1: 0, h0, h1, h2: h0 ^ h1, h0r, h1r, h2r: h0r ^ h1r }
    }

    /// Blocks of 16; a short last one is padded with zeros.
    fn update(&mut self, data: &[u8]) {
        for chunk in data.chunks(16) {
            let mut tmp = [0u8; 16];
            tmp[..chunk.len()].copy_from_slice(chunk);
            self.y1 ^= u64::from_be_bytes(tmp[..8].try_into().expect("8 bytes"));
            self.y0 ^= u64::from_be_bytes(tmp[8..].try_into().expect("8 bytes"));
            let (y0, y1) = (self.y0, self.y1);
            let (y0r, y1r) = (y0.reverse_bits(), y1.reverse_bits());
            let (y2, y2r) = (y0 ^ y1, y0r ^ y1r);
            let z0 = bmul64(y0, self.h0);
            let z1 = bmul64(y1, self.h1);
            let mut z2 = bmul64(y2, self.h2);
            let mut z0h = bmul64(y0r, self.h0r);
            let mut z1h = bmul64(y1r, self.h1r);
            let mut z2h = bmul64(y2r, self.h2r);
            z2 ^= z0 ^ z1;
            z2h ^= z0h ^ z1h;
            z0h = z0h.reverse_bits() >> 1;
            z1h = z1h.reverse_bits() >> 1;
            z2h = z2h.reverse_bits() >> 1;
            let mut v0 = z0;
            let mut v1 = z0h ^ z2;
            let mut v2 = z1 ^ z2h;
            let mut v3 = z1h;
            v3 = (v3 << 1) | (v2 >> 63);
            v2 = (v2 << 1) | (v1 >> 63);
            v1 = (v1 << 1) | (v0 >> 63);
            v0 <<= 1;
            v2 ^= v0 ^ (v0 >> 1) ^ (v0 >> 2) ^ (v0 >> 7);
            v1 ^= (v0 << 63) ^ (v0 << 62) ^ (v0 << 57);
            v3 ^= v1 ^ (v1 >> 1) ^ (v1 >> 2) ^ (v1 >> 7);
            v2 ^= (v1 << 63) ^ (v1 << 62) ^ (v1 << 57);
            self.y0 = v2;
            self.y1 = v3;
        }
    }

    fn result(&self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[..8].copy_from_slice(&self.y1.to_be_bytes());
        out[8..].copy_from_slice(&self.y0.to_be_bytes());
        out
    }
}

impl Drop for Ghash {
    fn drop(&mut self) {
        let mut w = [self.y0, self.y1, self.h0, self.h1, self.h2, self.h0r, self.h1r, self.h2r];
        wipe_words(&mut w);
        (self.y0, self.y1, self.h0, self.h1, self.h2, self.h0r, self.h1r, self.h2r) = (0, 0, 0, 0, 0, 0, 0, 0);
    }
}

// ---- GCM ----

fn inc32(ctr: &mut [u8; 16]) {
    for i in (12..16).rev() {
        ctr[i] = ctr[i].wrapping_add(1);
        if ctr[i] != 0 {
            break;
        }
    }
}

/// The tag over `aad` and the ciphertext `c`.
fn gcm_tag(aes: &Aes256, h: &[u8; 16], j0: &[u8; 16], aad: &[u8], c: &[u8]) -> [u8; 16] {
    let mut g = Ghash::new(h);
    g.update(aad);
    g.update(c);
    let mut lens = [0u8; 16];
    lens[..8].copy_from_slice(&((aad.len() as u64) * 8).to_be_bytes());
    lens[8..].copy_from_slice(&((c.len() as u64) * 8).to_be_bytes());
    g.update(&lens);
    let s = g.result();
    let mut ek = [0u8; 16];
    aes.encrypt(j0, &mut ek);
    let mut tag = [0u8; 16];
    for i in 0..16 {
        tag[i] = s[i] ^ ek[i];
    }
    wipe(&mut ek);
    tag
}

fn ctr_xor(aes: &Aes256, j0: &[u8; 16], input: &[u8], out: &mut [u8]) {
    let mut ctr = *j0;
    let mut ks = [0u8; 16];
    for (i, o) in input.chunks(16).zip(out.chunks_mut(16)) {
        inc32(&mut ctr);
        aes.encrypt(&ctr, &mut ks);
        for k in 0..i.len() {
            o[k] = i[k] ^ ks[k];
        }
    }
    wipe(&mut ks);
}

fn setup(key: &[u8], nonce: &[u8]) -> Option<(Aes256, [u8; 16], [u8; 16])> {
    let key: &[u8; 32] = key.try_into().ok()?;
    if nonce.len() != GCM_NONCE_SIZE {
        return None;
    }
    let aes = Aes256::new(key);
    let mut h = [0u8; 16];
    aes.encrypt(&[0; 16], &mut h);
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(nonce);
    j0[15] = 1;
    Some((aes, h, j0))
}

/// AES-256-GCM: the ciphertext followed by the 16-byte tag. None on a key or nonce of the
/// wrong size. Empty `aad` and `plain` are fine.
pub fn aes256gcm_seal(key: &[u8], nonce: &[u8], aad: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
    let (aes, mut h, j0) = setup(key, nonce)?;
    let mut out = vec![0u8; plain.len() + GCM_TAG_SIZE];
    ctr_xor(&aes, &j0, plain, &mut out[..plain.len()]);
    let tag = gcm_tag(&aes, &h, &j0, aad, &out[..plain.len()]);
    out[plain.len()..].copy_from_slice(&tag);
    wipe(&mut h);
    Some(out)
}

/// The inverse: None when the key, nonce, AAD or data is not what sealed it.
pub fn aes256gcm_open(key: &[u8], nonce: &[u8], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < GCM_TAG_SIZE {
        return None;
    }
    let (aes, mut h, j0) = setup(key, nonce)?;
    let clen = sealed.len() - GCM_TAG_SIZE;
    let tag = gcm_tag(&aes, &h, &j0, aad, &sealed[..clen]);
    wipe(&mut h);
    if !equal(&tag, &sealed[clen..]) {
        return None;
    }
    let mut out = vec![0u8; clen];
    ctr_xor(&aes, &j0, &sealed[..clen], &mut out);
    Some(out)
}
