// The checks every platform's runner makes of rdil-secret (DIL's dil::secret contract),
// included by tests/secret.rs here and by tests/android-device/secret_device.rs.

/// None when all held; else what did not.
pub fn round_trips() -> Option<&'static str> {
    if !rdil_secret::available() {
        return Some("not available");
    }
    let plain = b"a token \x00 with a NUL and \xff bytes".to_vec();
    let Some(sealed) = rdil_secret::seal("rdil-test", &plain) else { return Some("seal failed") };
    if sealed.windows(5).any(|w| w == b"token") {
        return Some("the blob carries the plaintext");
    }
    if rdil_secret::open("rdil-test", &sealed) != Some(plain.clone()) {
        return Some("open did not give back what was sealed");
    }
    // empty is a secret too
    let Some(empty) = rdil_secret::seal("rdil-test-empty", b"") else { return Some("seal of empty failed") };
    if rdil_secret::open("rdil-test-empty", &empty) != Some(Vec::new()) {
        return Some("empty did not round trip");
    }
    None
}

pub fn refusals() -> Option<&'static str> {
    let Some(sealed) = rdil_secret::seal("rdil-test-a", b"secret") else { return Some("seal failed") };
    if rdil_secret::open("rdil-test-b", &sealed).is_some() {
        return Some("another key_name opened it");
    }
    let mut bad = sealed.clone();
    let last = bad.len() - 1;
    bad[last] ^= 1;
    if rdil_secret::open("rdil-test-a", &bad).is_some() {
        return Some("a damaged blob opened");
    }
    if rdil_secret::open("rdil-test-a", b"garbage").is_some() || rdil_secret::open("rdil-test-a", b"").is_some() {
        return Some("garbage opened");
    }
    None
}
