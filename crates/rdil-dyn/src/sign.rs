//! Signed documents: Ed25519 verification (RFC 8032) and the SHA-512 it hashes with (FIPS
//! 180-4) (DIL's dil_dyn_sign.cpp).
//!
//! The field and group arithmetic is TweetNaCl's (Bernstein, van Gastel, Janssen, Lange,
//! Schwabe, Smetsers; public domain), kept close to the original so it can be read against
//! it. The curve constants it hard-codes are computed here from their definitions instead,
//! once. Verification touches only public data, so nothing here needs to run in constant
//! time.

use std::sync::{OnceLock, RwLock};

const H0: [u64; 8] = [0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1, 0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179];
const K: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc, 0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118, 0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2, 0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694, 0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65, 0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5, 0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4, 0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70, 0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df, 0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b, 0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30, 0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8, 0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8, 0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3, 0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec, 0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b, 0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178, 0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b, 0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c, 0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

fn sha512_block(h: &mut [u64; 8], p: &[u8]) {
    let mut w = [0u64; 80];
    for i in 0..16 {
        w[i] = u64::from_be_bytes(p[i * 8..i * 8 + 8].try_into().expect("8 bytes"));
    }
    for i in 16..80 {
        let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
        let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..80 {
        let t1 = hh.wrapping_add(e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41)).wrapping_add((e & f) ^ (!e & g)).wrapping_add(K[i]).wrapping_add(w[i]);
        let t2 = (a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39)).wrapping_add((a & b) ^ (a & c) ^ (b & c));
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (x, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
        *x = x.wrapping_add(v);
    }
}

/// The hash of several pieces one after another, as if joined.
fn sha512_parts(parts: &[&[u8]]) -> [u8; 64] {
    let mut h = H0;
    let mut buf = [0u8; 128];
    let mut fill = 0usize;
    let mut total = 0u64;
    for part in parts {
        let mut p: &[u8] = part;
        total = total.wrapping_add(p.len() as u64);
        while !p.is_empty() {
            let take = p.len().min(128 - fill);
            buf[fill..fill + take].copy_from_slice(&p[..take]);
            fill += take;
            p = &p[take..];
            if fill == 128 {
                sha512_block(&mut h, &buf);
                fill = 0;
            }
        }
    }
    buf[fill] = 0x80;
    fill += 1;
    if fill > 112 {
        buf[fill..].fill(0);
        sha512_block(&mut h, &buf);
        fill = 0;
    }
    buf[fill..].fill(0);
    buf[120..].copy_from_slice(&total.wrapping_mul(8).to_be_bytes()); // the high 64 bits stay 0
    sha512_block(&mut h, &buf);
    let mut out = [0u8; 64];
    for (i, w) in h.iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&w.to_be_bytes());
    }
    out
}

pub fn sha512(data: &[u8]) -> [u8; 64] {
    sha512_parts(&[data])
}

// ---- GF(2^255 - 19), sixteen 16-bit limbs (TweetNaCl) ----

type Gf = [i64; 16];
const GF0: Gf = [0; 16];
const GF1: Gf = {
    let mut g = [0; 16];
    g[0] = 1;
    g
};

fn gf(v: &[i64]) -> Gf {
    let mut g = [0; 16];
    g[..v.len()].copy_from_slice(v);
    g
}

fn car25519(o: &mut Gf) {
    for i in 0..16 {
        o[i] += 1 << 16;
        let c = o[i] >> 16;
        let j = if i < 15 { i + 1 } else { 0 };
        o[j] += c - 1 + if i == 15 { 37 * (c - 1) } else { 0 };
        o[i] -= c * 65536;
    }
}

fn sel25519(p: &mut Gf, q: &mut Gf, b: i64) {
    let c = !(b - 1);
    for i in 0..16 {
        let t = c & (p[i] ^ q[i]);
        p[i] ^= t;
        q[i] ^= t;
    }
}

fn pack25519(n: &Gf) -> [u8; 32] {
    let mut t = *n;
    let mut m = GF0;
    car25519(&mut t);
    car25519(&mut t);
    car25519(&mut t);
    for _ in 0..2 {
        m[0] = t[0] - 0xffed;
        for i in 1..15 {
            m[i] = t[i] - 0xffff - ((m[i - 1] >> 16) & 1);
            m[i - 1] &= 0xffff;
        }
        m[15] = t[15] - 0x7fff - ((m[14] >> 16) & 1);
        let b = (m[15] >> 16) & 1;
        m[14] &= 0xffff;
        sel25519(&mut t, &mut m, 1 - b);
    }
    let mut o = [0u8; 32];
    for i in 0..16 {
        o[2 * i] = (t[i] & 0xff) as u8;
        o[2 * i + 1] = (t[i] >> 8) as u8;
    }
    o
}

fn neq25519(a: &Gf, b: &Gf) -> bool {
    pack25519(a) != pack25519(b)
}

fn par25519(a: &Gf) -> u8 {
    pack25519(a)[0] & 1
}

fn unpack25519(n: &[u8]) -> Gf {
    let mut o = GF0;
    for i in 0..16 {
        o[i] = n[2 * i] as i64 + ((n[2 * i + 1] as i64) << 8);
    }
    o[15] &= 0x7fff;
    o
}

fn add_(a: &Gf, b: &Gf) -> Gf {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub_(a: &Gf, b: &Gf) -> Gf {
    std::array::from_fn(|i| a[i] - b[i])
}

fn mul(a: &Gf, b: &Gf) -> Gf {
    let mut t = [0i64; 31];
    for i in 0..16 {
        for j in 0..16 {
            t[i + j] += a[i] * b[j];
        }
    }
    for i in 0..15 {
        t[i] += 38 * t[i + 16];
    }
    let mut o = GF0;
    o.copy_from_slice(&t[..16]);
    car25519(&mut o);
    car25519(&mut o);
    o
}

fn sq(a: &Gf) -> Gf {
    mul(a, a)
}

fn inv25519(i: &Gf) -> Gf {
    let mut c = *i;
    for a in (0..=253).rev() {
        c = sq(&c);
        if a != 2 && a != 4 {
            c = mul(&c, i);
        }
    }
    c
}

fn pow2523(i: &Gf) -> Gf {
    let mut c = *i;
    for a in (0..=250).rev() {
        c = sq(&c);
        if a != 1 {
            c = mul(&c, i);
        }
    }
    c
}

/// The curve's constants, from their definitions (TweetNaCl writes them out).
struct Curve {
    d: Gf,
    d2: Gf,
    i: Gf,
    x: Gf,
    y: Gf,
}

/// Normalised as a packed and unpacked value is.
fn canon(g: &Gf) -> Gf {
    unpack25519(&pack25519(g))
}

fn curve() -> &'static Curve {
    static C: OnceLock<Curve> = OnceLock::new();
    C.get_or_init(|| {
        // d = -121665 / 121666
        let n = gf(&[0xdb41, 1]);
        let m = gf(&[0xdb42, 1]);
        let t = mul(&inv25519(&m), &n);
        let d = canon(&sub_(&GF0, &t));
        let d2 = canon(&add_(&d, &d));
        // sqrt(-1) = 2^((p - 1) / 4), the exponent 2^253 - 5
        let two = gf(&[2]);
        let mut i = GF1;
        for bit in (0..=252).rev() {
            i = sq(&i);
            if bit != 2 {
                i = mul(&i, &two);
            }
        }
        let i = canon(&i);
        // the base point: y = 4/5, and the even x
        let y = canon(&mul(&inv25519(&gf(&[5])), &gf(&[4])));
        let mut k = Curve { d, d2, i, x: GF0, y };
        let mut e = pack25519(&y);
        e[31] |= 0x80; // unpackneg hands back the x of the other sign
        let b = unpackneg(&e, &k).expect("the base point");
        k.x = canon(&b[0]);
        k
    })
}

type Point = [Gf; 4];

fn padd(p: &mut Point, q: &Point, k: &Curve) {
    let a = mul(&sub_(&p[1], &p[0]), &sub_(&q[1], &q[0]));
    let b = mul(&add_(&p[0], &p[1]), &add_(&q[0], &q[1]));
    let c = mul(&mul(&p[3], &q[3]), &k.d2);
    let d0 = mul(&p[2], &q[2]);
    let d = add_(&d0, &d0);
    let e = sub_(&b, &a);
    let f = sub_(&d, &c);
    let g = add_(&d, &c);
    let h = add_(&b, &a);
    p[0] = mul(&e, &f);
    p[1] = mul(&h, &g);
    p[2] = mul(&g, &f);
    p[3] = mul(&e, &h);
}

fn cswap(p: &mut Point, q: &mut Point, b: u8) {
    for i in 0..4 {
        sel25519(&mut p[i], &mut q[i], b as i64);
    }
}

fn pack(p: &Point) -> [u8; 32] {
    let zi = inv25519(&p[2]);
    let tx = mul(&p[0], &zi);
    let ty = mul(&p[1], &zi);
    let mut r = pack25519(&ty);
    r[31] ^= par25519(&tx) << 7;
    r
}

fn scalarmult(q: &mut Point, s: &[u8], k: &Curve) -> Point {
    let mut p: Point = [GF0, GF1, GF1, GF0];
    for i in (0..256).rev() {
        let b = (s[i / 8] >> (i & 7)) & 1;
        cswap(&mut p, q, b);
        let pc = p;
        padd(q, &pc, k);
        let pc = p;
        padd(&mut p, &pc, k);
        cswap(&mut p, q, b);
    }
    p
}

fn scalarbase(s: &[u8], k: &Curve) -> Point {
    let mut q: Point = [k.x, k.y, GF1, mul(&k.x, &k.y)];
    scalarmult(&mut q, s, k)
}

const L: [i64; 32] = [0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10];

fn mod_l(r: &mut [u8], x: &mut [i64; 64]) {
    for i in (32..64).rev() {
        let mut carry = 0;
        let mut j = i - 32;
        while j < i - 12 {
            x[j] += carry - 16 * x[i] * L[j - (i - 32)];
            carry = (x[j] + 128) >> 8;
            x[j] -= carry * 256;
            j += 1;
        }
        x[j] += carry;
        x[i] = 0;
    }
    let mut carry = 0;
    for j in 0..32 {
        x[j] += carry - (x[31] >> 4) * L[j];
        carry = x[j] >> 8;
        x[j] &= 255;
    }
    for j in 0..32 {
        x[j] -= carry * L[j];
    }
    for i in 0..32 {
        x[i + 1] += x[i] >> 8;
        r[i] = (x[i] & 255) as u8;
    }
}

fn reduce(r: &mut [u8; 64]) {
    let mut x = [0i64; 64];
    for i in 0..64 {
        x[i] = r[i] as i64;
    }
    *r = [0; 64];
    mod_l(&mut r[..], &mut x);
}

fn unpackneg(p: &[u8], k: &Curve) -> Option<Point> {
    let mut r: Point = [GF0, GF0, GF1, GF0];
    r[1] = unpack25519(p);
    let mut num = sq(&r[1]);
    let mut den = mul(&num, &k.d);
    num = sub_(&num, &r[2]);
    den = add_(&r[2], &den);
    let den2 = sq(&den);
    let den4 = sq(&den2);
    let den6 = mul(&den4, &den2);
    let mut t = mul(&den6, &num);
    t = mul(&t, &den);
    t = pow2523(&t);
    t = mul(&t, &num);
    t = mul(&t, &den);
    t = mul(&t, &den);
    r[0] = mul(&t, &den);
    let chk = mul(&sq(&r[0]), &den);
    if neq25519(&chk, &num) {
        r[0] = mul(&r[0], &k.i);
    }
    let chk = mul(&sq(&r[0]), &den);
    if neq25519(&chk, &num) {
        return None;
    }
    if par25519(&r[0]) == (p[31] >> 7) {
        r[0] = sub_(&GF0, &r[0]);
    }
    r[3] = mul(&r[0], &r[1]);
    Some(r)
}

/// S < L: a signature's scalar in canonical form (RFC 8032 5.1.7).
fn canonical_scalar(s: &[u8]) -> bool {
    for i in (0..32).rev() {
        if (s[i] as i64) < L[i] {
            return true;
        }
        if (s[i] as i64) > L[i] {
            return false;
        }
    }
    false // equal to L
}

pub fn ed25519_verify(sig: &[u8; 64], msg: &[u8], pk: &[u8; 32]) -> bool {
    let k = curve();
    if !canonical_scalar(&sig[32..]) {
        return false;
    }
    let Some(mut q) = unpackneg(pk, k) else { return false };
    // h = SHA-512(R || A || M) mod L
    let mut h = sha512_parts(&[&sig[..32], &pk[..], msg]);
    reduce(&mut h);
    let mut p = scalarmult(&mut q, &h, k); // [h](-A)
    let q2 = scalarbase(&sig[32..], k); // [S]B
    padd(&mut p, &q2, k);
    pack(&p) == sig[..32] // == R
}

/// RFC 8032's signing: what the preview's layout editor signs a document with. `seed` is
/// the private key's 32 bytes; answers the signature and the public key.
pub fn ed25519_sign(msg: &[u8], seed: &[u8; 32]) -> ([u8; 64], [u8; 32]) {
    let k = curve();
    let mut d = sha512(seed);
    d[0] &= 248;
    d[31] &= 127;
    d[31] |= 64;
    let pk = pack(&scalarbase(&d[..32], k));
    // r = SHA-512(prefix || M) mod L, and R = [r]B
    let mut r = sha512_parts(&[&d[32..], msg]);
    reduce(&mut r);
    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&pack(&scalarbase(&r[..32], k)));
    // S = (r + SHA-512(R || A || M) * a) mod L
    let mut h = sha512_parts(&[&sig[..32], &pk, msg]);
    reduce(&mut h);
    let mut x = [0i64; 64];
    for i in 0..32 {
        x[i] = r[i] as i64;
    }
    for i in 0..32 {
        for j in 0..32 {
            x[i + j] += h[i] as i64 * d[j] as i64;
        }
    }
    mod_l(&mut sig[32..], &mut x);
    (sig, pk)
}

// ---- keys and trusted documents ----

fn strip_space(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n')).collect()
}

/// DIL's dil::base64_decode: spaces skipped, '=' only at the end, empty on anything else.
fn base64_decode(s: &str) -> Vec<u8> {
    let value = |c: u8| -> i32 {
        match c {
            b'A'..=b'Z' => (c - b'A') as i32,
            b'a'..=b'z' => (c - b'a') as i32 + 26,
            b'0'..=b'9' => (c - b'0') as i32 + 52,
            b'+' => 62,
            b'/' => 63,
            _ => -1,
        }
    };
    let mut out = Vec::new();
    let (mut acc, mut bits, mut pads, mut used) = (0u32, 0i32, 0usize, 0usize);
    for &c in s.as_bytes() {
        if matches!(c, b' ' | b'\n' | b'\r' | b'\t') {
            continue;
        }
        if c == b'=' {
            pads += 1;
            continue;
        }
        let v = value(c);
        if v < 0 || pads != 0 {
            return Vec::new();
        }
        acc = (acc << 6) | v as u32;
        bits += 6;
        used += 1;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    if used % 4 == 1 || pads > 2 || (pads != 0 && (used + pads) % 4 != 0) {
        return Vec::new();
    }
    out
}

fn base64_encode(p: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in p.chunks(3) {
        let v = (c[0] as u32) << 16 | c.get(1).map_or(0, |&b| (b as u32) << 8) | c.get(2).map_or(0, |&b| b as u32);
        out.push(A[(v >> 18) as usize & 63] as char);
        out.push(A[(v >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { A[(v >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { A[v as usize & 63] as char } else { '=' });
    }
    out
}

/// The base64 between PEM armour lines, or the text itself; None when the armour is broken.
fn pem_body(text: &str, from_body: bool) -> Option<String> {
    let Some(begin) = text.find("-----BEGIN") else { return Some(text.to_string()) };
    let body = text[begin..].find('\n').map(|b| begin + b)?;
    let end = if from_body { text[body..].find("-----END").map(|e| body + e) } else { text.find("-----END") }?;
    if end < body {
        return None;
    }
    Some(text[body + 1..end].to_string())
}

fn hex_or_base64(s: &str) -> Vec<u8> {
    if s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()) {
        (0..32).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap_or(0)).collect()
    } else {
        base64_decode(s)
    }
}

const SPKI: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
const PKCS8: [u8; 16] = [0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];

fn decode_key(text: &str) -> Option<[u8; 32]> {
    let s = strip_space(&pem_body(text, false)?);
    let mut raw = hex_or_base64(&s);
    // an X.509 SubjectPublicKeyInfo for Ed25519 (what openssl writes): a fixed 12-byte
    // prefix, then the key
    if raw.len() == 44 && raw[..12] == SPKI {
        raw.drain(..12);
    }
    raw.try_into().ok()
}

fn trusted() -> &'static RwLock<Option<[u8; 32]>> {
    static T: RwLock<Option<[u8; 32]>> = RwLock::new(None);
    &T
}

/// The key: base64 or hex of its 32 bytes, or a PEM / base64 SubjectPublicKeyInfo. False,
/// and nothing changed, when it is none of those.
pub fn set_trusted_key(key: &str) -> bool {
    let Some(k) = decode_key(key) else { return false };
    *trusted().write().unwrap_or_else(|e| e.into_inner()) = Some(k);
    true
}

pub fn clear_trusted_key() {
    *trusted().write().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn has_trusted_key() -> bool {
    trusted().read().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// `signature`: its 64 bytes raw, or in base64. False when no key is set.
pub fn verify_signature(bytes: &[u8], signature: &[u8]) -> bool {
    let Some(key) = *trusted().read().unwrap_or_else(|e| e.into_inner()) else { return false };
    let sig = if signature.len() == 64 { signature.to_vec() } else { base64_decode(&strip_space(&String::from_utf8_lossy(signature))) };
    let Ok(sig) = <[u8; 64]>::try_from(sig) else { return false };
    ed25519_verify(&sig, bytes, &key)
}

/// `bytes` signed with `private_key` (the PEM `openssl genpkey -algorithm ed25519` writes,
/// or the bare seed in base64 or hex): (the signature in base64, the public key as the
/// base64 SubjectPublicKeyInfo set_trusted_key() takes).
pub fn sign_document(bytes: &[u8], private_key: &str) -> Result<(String, String), String> {
    let s = strip_space(&pem_body(private_key, true).ok_or("the key file's PEM armour is broken")?);
    let mut raw = hex_or_base64(&s);
    if raw.len() == 48 && raw[..16] == PKCS8 {
        raw.drain(..16);
    }
    let seed: [u8; 32] = raw.try_into().map_err(|_| "not an Ed25519 private key (a PEM from `openssl genpkey -algorithm ed25519`, or its 32-byte seed)".to_string())?;
    let (sig, pk) = ed25519_sign(bytes, &seed);
    if !ed25519_verify(&sig, bytes, &pk) {
        return Err("the signature did not verify against its own key".into());
    }
    let mut spki = SPKI.to_vec();
    spki.extend_from_slice(&pk);
    Ok((base64_encode(&sig), base64_encode(&spki)))
}
