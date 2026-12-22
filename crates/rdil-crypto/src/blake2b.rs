//! BLAKE2b, RFC 7693 (DIL's dil_crypto_blake2b.cpp): streaming, for blake2b() and
//! Argon2id's H and H'.

use crate::util::{wipe, wipe_words};

const IV: [u64; 8] = [0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1, 0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179];

const SIGMA: [[usize; 16]; 12] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
];

#[inline(always)]
fn g(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

pub(crate) struct Blake2b {
    h: [u64; 8],
    t: [u64; 2],
    buf: [u8; 128],
    used: usize,
    out_len: usize,
}

impl Blake2b {
    /// `out_len` 1..64, `key` 0..64 bytes.
    pub(crate) fn new(out_len: usize, key: &[u8]) -> Blake2b {
        let mut h = IV;
        h[0] ^= 0x0101_0000 ^ ((key.len() as u64) << 8) ^ out_len as u64;
        let mut s = Blake2b { h, t: [0, 0], buf: [0; 128], used: 0, out_len };
        if !key.is_empty() {
            let mut block = [0u8; 128];
            block[..key.len()].copy_from_slice(key);
            s.update(&block);
            wipe(&mut block);
        }
        s
    }

    /// `blocks` whole blocks from `p`, each counted as `count` bytes; the final flag on
    /// them when `last`.
    fn compress(&mut self, p: &[u8], count: u64, last: bool) {
        let mut m = [0u64; 16];
        let mut v = [0u64; 16];
        for blk in p.as_chunks::<128>().0 {
            self.t[0] = self.t[0].wrapping_add(count);
            if self.t[0] < count {
                self.t[1] = self.t[1].wrapping_add(1);
            }
            for (i, w) in m.iter_mut().enumerate() {
                *w = u64::from_le_bytes(blk[8 * i..8 * i + 8].try_into().expect("8 bytes"));
            }
            v[..8].copy_from_slice(&self.h);
            v[8..].copy_from_slice(&IV);
            v[12] ^= self.t[0];
            v[13] ^= self.t[1];
            if last {
                v[14] = !v[14];
            }
            for s in &SIGMA {
                g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
                g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
                g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
                g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
                g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
                g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
                g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
                g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
            }
            for i in 0..8 {
                self.h[i] ^= v[i] ^ v[i + 8];
            }
        }
        wipe_words(&mut m);
        wipe_words(&mut v);
    }

    /// The last block is compressed by finish(), with the final flag, so a block is only
    /// compressed once more data shows up after it.
    pub(crate) fn update(&mut self, mut p: &[u8]) {
        if p.is_empty() {
            return;
        }
        let fill = 128 - self.used;
        if p.len() > fill {
            self.buf[self.used..].copy_from_slice(&p[..fill]);
            let b = self.buf;
            self.compress(&b, 128, false);
            self.used = 0;
            p = &p[fill..];
            // whole blocks from the caller's bytes, keeping back the last one
            if p.len() > 128 {
                let blocks = (p.len() - 1) / 128;
                self.compress(&p[..blocks * 128], 128, false);
                p = &p[blocks * 128..];
            }
        }
        self.buf[self.used..self.used + p.len()].copy_from_slice(p);
        self.used += p.len();
    }

    pub(crate) fn update_le32(&mut self, v: u32) {
        self.update(&v.to_le_bytes());
    }

    /// Writes out_len bytes, then wipes the state.
    pub(crate) fn finish(mut self, out: &mut [u8]) {
        self.buf[self.used..].fill(0);
        let b = self.buf;
        self.compress(&b, self.used as u64, true);
        let mut full = [0u8; 64];
        for (i, w) in self.h.iter().enumerate() {
            full[8 * i..8 * i + 8].copy_from_slice(&w.to_le_bytes());
        }
        out[..self.out_len].copy_from_slice(&full[..self.out_len]);
        wipe(&mut full);
        wipe_words(&mut self.h);
        wipe(&mut self.buf);
    }
}

/// BLAKE2b with `out_len` (1..64) bytes out; `key` up to 64 bytes (empty: unkeyed). Empty
/// on a size out of range.
pub fn blake2b(data: &[u8], out_len: usize, key: &[u8]) -> Vec<u8> {
    if !(1..=64).contains(&out_len) || key.len() > 64 {
        return Vec::new();
    }
    let mut s = Blake2b::new(out_len, key);
    s.update(data);
    let mut out = vec![0u8; out_len];
    s.finish(&mut out);
    out
}
