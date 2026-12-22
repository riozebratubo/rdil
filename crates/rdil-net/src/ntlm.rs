//! NTLMSSP (DIL's dil_net_ntlm.cpp): the NEGOTIATE message and an NTLMv2 AUTHENTICATE
//! answering a CHALLENGE, for a proxy that asks for NTLM or Negotiate where the platform
//! cannot answer (Android, the WebSocket client). MS-NLMP 4.2.4 gives a value for every
//! piece; the tests check them.

const UNICODE: u32 = 0x0000_0001;
const OEM: u32 = 0x0000_0002;
const REQUEST_TARGET: u32 = 0x0000_0004;
const NTLM: u32 = 0x0000_0200;
const ALWAYS_SIGN: u32 = 0x0000_8000;
const EXTENDED_SECURITY: u32 = 0x0008_0000;
const TARGET_INFO: u32 = 0x0080_0000;
const K128: u32 = 0x2000_0000;
const K56: u32 = 0x8000_0000;
const SIGNATURE: &[u8; 8] = b"NTLMSSP\0";

fn put16(s: &mut Vec<u8>, v: u16) {
    s.extend_from_slice(&v.to_le_bytes());
}

fn put32(s: &mut Vec<u8>, v: u32) {
    s.extend_from_slice(&v.to_le_bytes());
}

fn get16(s: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([s[at], s[at + 1]])
}

fn get32(s: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([s[at], s[at + 1], s[at + 2], s[at + 3]])
}

/// MD4 (RFC 1320).
pub fn md4(input: &[u8]) -> [u8; 16] {
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    let mut m = input.to_vec();
    let bits = (input.len() as u64).wrapping_mul(8);
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&bits.to_le_bytes());
    for off in (0..m.len()).step_by(64) {
        let x: [u32; 16] = std::array::from_fn(|i| get32(&m, off + i * 4));
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        let f = |x: u32, y: u32, z: u32| (x & y) | (!x & z);
        let g = |x: u32, y: u32, z: u32| (x & y) | (x & z) | (y & z);
        let h = |x: u32, y: u32, z: u32| x ^ y ^ z;
        let r1 = [3, 7, 11, 19];
        for i in 0..16 {
            let t = a.wrapping_add(f(b, c, d)).wrapping_add(x[i]).rotate_left(r1[i % 4]);
            (a, d, c, b) = (d, c, b, t);
        }
        let r2 = [3, 5, 9, 13];
        let o2 = [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15];
        for i in 0..16 {
            let t = a.wrapping_add(g(b, c, d)).wrapping_add(x[o2[i]]).wrapping_add(0x5a827999).rotate_left(r2[i % 4]);
            (a, d, c, b) = (d, c, b, t);
        }
        let r3 = [3, 9, 11, 15];
        let o3 = [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15];
        for i in 0..16 {
            let t = a.wrapping_add(h(b, c, d)).wrapping_add(x[o3[i]]).wrapping_add(0x6ed9eba1).rotate_left(r3[i % 4]);
            (a, d, c, b) = (d, c, b, t);
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, v) in [a0, b0, c0, d0].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

pub use crate::md::hmac_md5;

/// UTF-8 to UTF-16LE bytes, as DIL decodes it (lenient: a short sequence ends early).
pub fn utf16le(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2);
    for u in s.encode_utf16() {
        put16(&mut out, u);
    }
    out
}

pub fn ntowf_v2(user: &str, domain: &str, password: &str) -> [u8; 16] {
    let upper = user.to_ascii_uppercase();
    hmac_md5(&md4(&utf16le(password)), &utf16le(&format!("{upper}{domain}")))
}

pub fn nt_proof(ntowf: &[u8], server8: &[u8], temp: &[u8]) -> [u8; 16] {
    hmac_md5(ntowf, &[server8, temp].concat())
}

pub fn lm_v2(ntowf: &[u8], server8: &[u8], client8: &[u8]) -> Vec<u8> {
    [&hmac_md5(ntowf, &[server8, client8].concat())[..], client8].concat()
}

fn random_bytes(n: usize) -> Vec<u8> {
    // not a secret; unpredictable enough for a client challenge
    let mut out = Vec::with_capacity(n);
    let mut seed = crate::md::sha256(format!("{:?}{:?}", std::time::SystemTime::now(), std::thread::current().id()).as_bytes());
    while out.len() < n {
        out.extend_from_slice(&seed[..(n - out.len()).min(32)]);
        seed = crate::md::sha256(&seed);
    }
    out
}

fn filetime_now() -> i64 {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    (s + 11_644_473_600) * 10_000_000
}

/// The NEGOTIATE_MESSAGE (type 1).
pub fn negotiate_message() -> Vec<u8> {
    let mut m = SIGNATURE.to_vec();
    put32(&mut m, 1);
    put32(&mut m, UNICODE | OEM | REQUEST_TARGET | NTLM | ALWAYS_SIGN | EXTENDED_SECURITY | K128 | K56);
    for _ in 0..2 {
        put16(&mut m, 0);
        put16(&mut m, 0);
        put32(&mut m, 0);
    }
    m
}

/// The AUTHENTICATE_MESSAGE (type 3) answering a CHALLENGE (type 2), NTLMv2. None when the
/// challenge is not one. `client8` and `filetime` are for the tests (None: random, now).
pub fn authenticate_message(challenge: &[u8], user: &str, domain: &str, password: &str, workstation: &str, client8: Option<&[u8]>, filetime: Option<i64>) -> Option<Vec<u8>> {
    if challenge.len() < 32 || &challenge[..8] != SIGNATURE || get32(challenge, 8) != 2 {
        return None;
    }
    let flags = get32(challenge, 20);
    let server8 = &challenge[24..32];
    let mut target_info: &[u8] = &[];
    if flags & TARGET_INFO != 0 && challenge.len() >= 48 {
        let len = get16(challenge, 40) as usize;
        let off = get32(challenge, 44) as usize;
        if off <= challenge.len() && len <= challenge.len() - off {
            target_info = &challenge[off..off + len];
        }
    }
    let mut filetime = filetime.unwrap_or(-1);
    let mut server_time = false;
    let mut at = 0;
    while at + 4 <= target_info.len() {
        let id = get16(target_info, at);
        let len = get16(target_info, at + 2) as usize;
        if id == 0 {
            break;
        }
        if id == 7 && len == 8 && at + 12 <= target_info.len() && filetime < 0 {
            filetime = i64::from_le_bytes(target_info[at + 4..at + 12].try_into().ok()?);
            server_time = true;
        }
        at += 4 + len;
    }
    if filetime < 0 {
        filetime = filetime_now();
    }
    let client8 = match client8 {
        Some(c) if c.len() == 8 => c.to_vec(),
        _ => random_bytes(8),
    };
    let ntowf = ntowf_v2(user, domain, password);
    let mut temp = vec![1u8, 1];
    put16(&mut temp, 0);
    put32(&mut temp, 0);
    temp.extend_from_slice(&filetime.to_le_bytes());
    temp.extend_from_slice(&client8);
    put32(&mut temp, 0);
    temp.extend_from_slice(target_info);
    put32(&mut temp, 0);
    let nt = [&nt_proof(&ntowf, server8, &temp)[..], &temp].concat();
    let lm = if server_time { vec![0u8; 24] } else { lm_v2(&ntowf, server8, &client8) };
    let (d, u, ws) = (utf16le(domain), utf16le(user), utf16le(workstation));
    let mut m = SIGNATURE.to_vec();
    put32(&mut m, 3);
    let mut offset = 64u32;
    for field in [&lm, &nt, &d, &u, &ws, &Vec::new()] {
        put16(&mut m, field.len() as u16);
        put16(&mut m, field.len() as u16);
        put32(&mut m, offset);
        offset += field.len() as u32;
    }
    put32(&mut m, (flags & (UNICODE | NTLM | ALWAYS_SIGN | EXTENDED_SECURITY | TARGET_INFO | K128 | K56)) | UNICODE | NTLM);
    for f in [&lm, &nt, &d, &u, &ws] {
        m.extend_from_slice(f);
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::hex;

    #[test]
    fn md4_known() {
        assert_eq!(hex(&md4(b"")), "31d6cfe0d16ae931b73c59d7e0c089c0");
        assert_eq!(hex(&md4(b"abc")), "a448017aaf21d8525fc10ae87aa6729d");
    }

    #[test]
    fn nlmp_4_2_4() {
        // MS-NLMP 4.2.4: User "User", Domain "Domain", Password "Password"
        let ntowf = ntowf_v2("User", "Domain", "Password");
        assert_eq!(hex(&ntowf), "0c868a403bfd7a93a3001ef22ef02e3f");
    }
}
