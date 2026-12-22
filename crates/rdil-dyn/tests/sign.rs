//! DIL's tests/runtime-dyn DynSign: SHA-512 against hashlib, Ed25519 against RFC 8032 and
//! tampering, a trusted key's forms, signing (the layout editor's), and what verifying costs.
//!
//!   cargo test -p rdil-dyn --test sign

#[path = "common/vectors.rs"]
mod vectors;
use rdil_dyn::*;
use vectors::{LONG_SIG, VECTORS};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn long_message() -> Vec<u8> {
    (0..3).flat_map(|_| 0..=255u8).collect()
}

const PEM: &str = "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEA11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=\n-----END PUBLIC KEY-----\n";

#[test]
fn sha512_matches_hashlib() {
    assert_eq!(hex(&sha512(b"abc")), "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f");
    assert_eq!(hex(&sha512(b"")), "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e");
    assert_eq!(hex(&sha512(&long_message())), "f1721f49518ee462a3d81def26d81037cd474b4254b85ad7c8f1509594d0177bbb996ee9625813852bacac108c2a72c83a8587050fec1dcda64730d6470953e6");
}

#[test]
fn ed25519_verifies_rfc8032_and_refuses_tampering() {
    for (pk, sig, msg) in VECTORS {
        let mut s = **sig;
        assert!(ed25519_verify(&s, msg, pk));
        s[5] ^= 1; // R
        assert!(!ed25519_verify(&s, msg, pk));
        s[5] ^= 1;
        s[40] ^= 1; // S
        assert!(!ed25519_verify(&s, msg, pk));
        s[40] ^= 1;
        s[63] |= 0xf0; // S >= L: not canonical
        assert!(!ed25519_verify(&s, msg, pk));
        let mut other = msg.to_vec();
        other.push(b'x');
        assert!(!ed25519_verify(sig, &other, pk));
        let mut pk2 = **pk;
        pk2[3] ^= 0x10;
        assert!(!ed25519_verify(sig, msg, &pk2));
    }
    assert!(ed25519_verify(LONG_SIG, &long_message(), VECTORS[0].0));
}

#[test]
fn signing_round_trips_and_matches_rfc8032() {
    // RFC 8032 7.1 test 1: the seed 9d61...; its public key and signature are vector 0
    let seed: [u8; 32] = std::array::from_fn(|i| u8::from_str_radix(&"9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"[2 * i..2 * i + 2], 16).unwrap_or(0));
    let (sig, pk) = ed25519_sign(b"", &seed);
    assert_eq!(&pk, VECTORS[0].0);
    assert_eq!(&sig, VECTORS[0].1);
    let (b64, spki) = sign_document(b"{}", "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60").expect("signs");
    assert!(set_trusted_key(&spki));
    assert!(verify_signature(b"{}", b64.as_bytes()));
    clear_trusted_key();
}

#[test]
fn a_trusted_key_is_read_in_its_forms() {
    let doc = br#"{"type":"Text","text":"signed"}"#;
    let sig = "RYiAKxWzCWADwybmBnrbbG6arJfbbiXzTnghgy8XFCV9gOwls8ds+ink46Rn98hq7RTq81jGRur5UYEf2SZLDw==";
    clear_trusted_key();
    assert!(!set_trusted_key("not a key"));
    assert!(!has_trusted_key());
    assert!(set_trusted_key(PEM));
    assert!(verify_signature(doc, sig.as_bytes()));
    let mut more = doc.to_vec();
    more.push(b' ');
    assert!(!verify_signature(&more, sig.as_bytes()));
    // the same key as raw base64, and the raw signature bytes
    assert!(set_trusted_key("11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo="));
    let raw = rdil_test_b64(sig);
    assert_eq!(raw.len(), 64);
    assert!(verify_signature(doc, &raw));
    clear_trusted_key();
    assert!(!verify_signature(doc, &raw));
}

fn rdil_test_b64(s: &str) -> Vec<u8> {
    const A: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut acc, mut bits, mut out) = (0u32, 0, Vec::new());
    for c in s.chars().filter(|&c| c != '=') {
        acc = (acc << 6) | A.find(c).unwrap_or(0) as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

#[test]
fn verifying_costs() {
    let m = long_message();
    let reps = 50;
    let t0 = std::time::Instant::now();
    for _ in 0..reps {
        assert!(ed25519_verify(LONG_SIG, &m, VECTORS[0].0));
    }
    eprintln!("  ed25519 verify: {:.2} ms", t0.elapsed().as_secs_f64() * 1000.0 / reps as f64);
}
