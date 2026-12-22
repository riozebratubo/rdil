// rdil-secret on the phone (R14d; DIL's dil::secret on Android): AES-256-GCM under an
// AndroidKeyStore key, through dil.DilSecret dexed from rdil-secret/java.
//
//   .\tests\rdil-test-device.ps1 -Serial <s> -TestArgs SecretPhone

use rdil_test::*;

#[allow(dead_code)]
mod common {
    include!("../../crates/rdil-secret/tests/common/mod.rs");
}

rdil_test!(SecretPhone, available_on_the_phone, {
    verify!(rdil_secret::available());
});

rdil_test!(SecretPhone, round_trips, {
    compare!(common::round_trips(), None);
});

rdil_test!(SecretPhone, refusals, {
    compare!(common::refusals(), None);
});

rdil_test!(SecretPhone, a_blob_is_the_keystores_iv_then_the_ciphertext, {
    let Some(b) = rdil_secret::seal("rdil-test-shape", b"0123456789") else {
        fail!("seal failed");
    };
    // one byte of IV length (12), the IV, 10 bytes of ciphertext, the 16-byte tag
    compare!(b[0], 12u8);
    compare!(b.len(), 1 + 12 + 10 + 16);
});
