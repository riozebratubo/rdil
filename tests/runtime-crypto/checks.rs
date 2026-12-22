// DIL's tests/runtime-crypto/crypto-vectors.cpp: rdil-crypto's known answers -- the RFC /
// NIST vectors, then vectors.rs (DIL's vectors.inc: hashlib, hmac and `cryptography`, i.e.
// OpenSSL). AES-GCM runs twice, on the CPU's instructions and forced into software.
// Included by crypto_vectors.rs (the desktop) and tests/android-device's crypto_device.rs.

use rdil_crypto::*;
use rdil_test::*;

pub struct HashCase {
    pub msg: &'static str,
    pub digest: &'static str,
}
pub struct KeyedCase {
    pub key: &'static str,
    pub msg: &'static str,
    pub out_len: usize,
    pub digest: &'static str,
}
pub struct Argon2Case {
    pub t: u32,
    pub m: u32,
    pub p: u32,
    pub pw: &'static str,
    pub salt: &'static str,
    pub secret: &'static str,
    pub ad: &'static str,
    pub tag: &'static str,
}
pub struct GcmCase {
    pub key: &'static str,
    pub nonce: &'static str,
    pub aad: &'static str,
    pub plain: &'static str,
    pub sealed: &'static str,
}

include!("vectors.rs");

fn unhex(h: &str) -> Vec<u8> {
    (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap_or(0)).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn fixed_vectors() {
    // FIPS 180-4 / RFC 4231 case 2
    compare!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    // RFC 1321 A.5, FIPS 180-4 examples
    compare!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
    compare!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
    compare!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
    compare!(hex(&sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
    compare!(hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    // RFC 7693 appendix A
    compare!(hex(&blake2b(b"abc", 64, b"")), "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923");
    // RFC 9106 section 5.3
    let p = Argon2Params { t_cost: 3, m_cost_kib: 32, parallelism: 4 };
    compare!(hex(&argon2id(&[1; 32], &[2; 16], &p, 32, &[3; 8], &[4; 12])), "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659");
    // GCM spec test cases 13 and 14 (AES-256)
    compare!(aes256gcm_seal(&[0; 32], &[0; 12], b"", b"").map(|s| hex(&s)), Some("530f8afbc74536b9a963b4f1c4cb738b".to_string()));
    compare!(aes256gcm_seal(&[0; 32], &[0; 12], b"", &[0; 16]).map(|s| hex(&s)), Some("cea7403d4d606b6e074ec5d3baf39d18d0d1c8a799996bf0265b98b5d48ab919".to_string()));
}

fn generated_vectors() {
    for h in SHA256 {
        compare!(hex(&sha256(&unhex(h.msg))), h.digest);
    }
    for h in MD5 {
        compare!(hex(&md5(&unhex(h.msg))), h.digest);
    }
    for h in SHA1 {
        compare!(hex(&sha1(&unhex(h.msg))), h.digest);
    }
    for h in HMAC {
        compare!(hex(&hmac_sha256(&unhex(h.key), &unhex(h.msg))), h.digest);
    }
    for h in BLAKE2B {
        compare!(hex(&blake2b(&unhex(h.msg), h.out_len, &unhex(h.key))), h.digest);
    }
    for a in ARGON2 {
        let p = Argon2Params { t_cost: a.t, m_cost_kib: a.m, parallelism: a.p };
        compare!(hex(&argon2id(&unhex(a.pw), &unhex(a.salt), &p, a.tag.len() / 2, &unhex(a.secret), &unhex(a.ad))), a.tag);
    }
}

fn gcm_vectors() {
    for g in GCM {
        let (key, nonce, aad, plain) = (unhex(g.key), unhex(g.nonce), unhex(g.aad), unhex(g.plain));
        let sealed = aes256gcm_seal(&key, &nonce, &aad, &plain);
        compare!(sealed.as_deref().map(hex), Some(g.sealed.to_string()));
        compare!(aes256gcm_open(&key, &nonce, &aad, &unhex(g.sealed)), Some(plain.clone()));
        // every kind of tampering fails
        let mut bad = unhex(g.sealed);
        let mid = bad.len() / 2;
        bad[mid] ^= 1;
        verify!(aes256gcm_open(&key, &nonce, &aad, &bad).is_none());
        let mut bad_aad = aad.clone();
        bad_aad.push(b'x');
        verify!(aes256gcm_open(&key, &nonce, &bad_aad, &unhex(g.sealed)).is_none());
        let mut bad_nonce = nonce.clone();
        bad_nonce[0] ^= 0x80;
        verify!(aes256gcm_open(&key, &bad_nonce, &aad, &unhex(g.sealed)).is_none());
    }
}

rdil_test!(CryptoVectors, fixed, {
    fixed_vectors();
});

rdil_test!(CryptoVectors, generated, {
    generated_vectors();
});

rdil_test!(CryptoVectors, gcm_on_this_cpu, {
    gcm_vectors();
});

rdil_test!(CryptoVectors, gcm_and_fixed_in_software, {
    // (where there are no instructions this is the same lane again)
    aes_force_software(true);
    fixed_vectors();
    gcm_vectors();
    aes_force_software(false);
});

rdil_test!(CryptoVectors, streamed_hashes_match_one_call, {
    // pieces of every size from 1 to 130, across and inside the 64-byte blocks
    let data: Vec<u8> = (0..3001u32).map(|k| (k * 131 + (k >> 3)) as u8).collect();
    for piece in 1..=130 {
        let (mut m, mut s1, mut s2) = (Md5::new(), Sha1::new(), Sha256::new());
        for c in data.chunks(piece) {
            m.update(c);
            s1.update(c);
            s2.update(c);
        }
        compare!(m.finish(), md5(&data));
        compare!(s1.finish(), sha1(&data));
        compare!(s2.finish(), sha256(&data));
    }
});

rdil_test!(CryptoVectors, base64_and_random, {
    for n in 0..70 {
        let b = random_bytes(n);
        compare!(b.len(), n);
        compare!(base64url_decode(&base64url_encode(&b)), Some(b.clone()));
        compare!(base64_decode(&base64_encode(&b)), Some(b.clone()));
    }
    verify!(base64url_decode("ab+c").is_none());
    verify!(base64url_decode("a").is_none());
    verify!(base64url_decode("ab=").is_none());
    compare!(base64_decode("aGVs\nbG8="), Some(b"hello".to_vec()));
    compare!(base64url_encode(&[0xfb, 0xff]), "-_8");
    verify!(random_bytes(32) != random_bytes(32));
});

rdil_test!(CryptoVectors, wrong_sizes_are_refused, {
    verify!(aes256gcm_seal(&[b'k'; 31], &[b'n'; 12], b"", b"x").is_none());
    verify!(aes256gcm_seal(&[b'k'; 32], &[b'n'; 16], b"", b"x").is_none());
    verify!(aes256gcm_open(&[b'k'; 32], &[b'n'; 12], b"", b"short").is_none());
    let mut p = Argon2Params { m_cost_kib: 4, ..Argon2Params::default() };
    verify!(argon2id(b"pw", b"saltsalt", &p, 32, b"", b"").is_empty());
    p.m_cost_kib = 64;
    verify!(argon2id(b"pw", b"short", &p, 32, b"", b"").is_empty());
});

rdil_test!(CryptoVectors, timing_at_an_apps_parameters, {
    // what an app does once per device: t=3, 64 MiB, one lane (reported, not judged)
    let t0 = std::time::Instant::now();
    let k = argon2id(b"correct horse battery staple", &[b's'; 16], &Argon2Params::default(), 32, b"", b"");
    compare!(k.len(), 32);
    let argon_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let (key, nonce, data) = (random_bytes(32), random_bytes(12), vec![b'x'; 1 << 20]);
    let t0 = std::time::Instant::now();
    verify!(aes256gcm_seal(&key, &nonce, b"", &data).is_some());
    let hw_ms = t0.elapsed().as_secs_f64() * 1000.0;
    aes_force_software(true);
    let t0 = std::time::Instant::now();
    verify!(aes256gcm_seal(&key, &nonce, b"", &data).is_some());
    let sw_ms = t0.elapsed().as_secs_f64() * 1000.0;
    aes_force_software(false);
    eprintln!("aes hardware: {}; argon2id t=3 m=64MiB p=1: {argon_ms:.0} ms; aes-256-gcm 1 MiB: {hw_ms:.1} ms (this cpu), {sw_ms:.1} ms (software)", aes_hardware());
});
