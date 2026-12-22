// rdil-crypto on the phone (R14d; DIL's crypto-vectors-android.ps1): the desktop suite's
// known answers, on the ARMv8 Cryptography Extensions and in software.
//
//   .\tests\rdil-test-device.ps1 -Serial <s> -TestArgs CryptoVectors

#[allow(dead_code)]
mod checks {
    include!("../runtime-crypto/checks.rs");
}
