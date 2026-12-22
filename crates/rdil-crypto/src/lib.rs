//! The few primitives an app needs to keep data of its own encrypted (DIL's dil::crypto,
//! dil/crypto): random bytes, a password-hashing function to turn a passphrase into a key,
//! and an authenticated cipher to seal data with that key.
//!
//! ```text
//! random_bytes   the operating system's generator (rdil_sys::random)
//! sha256, hmac   FIPS 180-4, RFC 2104
//! sha1, md5      FIPS 180-4, RFC 1321 (file checksums only)
//! blake2b        RFC 7693, 1..64 bytes out, optionally keyed
//! argon2id       RFC 9106, version 0x13
//! aes256gcm      NIST SP 800-38D, 96-bit nonces, 128-bit tags
//! base64url      RFC 4648 section 5, without padding
//! ```
//!
//! Portable: nothing here depends on a platform's crypto library, so a sealed blob is
//! byte-for-byte the same whichever platform made it, and opens on any other (and on DIL's).
//! AES runs on the CPU's AES instructions where it has them (AES-NI on x86, the ARMv8
//! Cryptography Extensions on arm64) and otherwise on a constant-time software path; GHASH
//! is constant-time everywhere. Nothing branches on, or indexes memory by, a secret.
//!
//! Any thread. Byte strings are `&[u8]` in and `Vec<u8>` out.

mod aes;
mod argon2;
mod blake2b;
mod md;
mod util;

pub use aes::{GCM_NONCE_SIZE, GCM_TAG_SIZE, KEY_SIZE, aes_force_software, aes_hardware, aes256gcm_open, aes256gcm_seal};
pub use argon2::{Argon2Params, argon2id};
pub use blake2b::blake2b;
pub use md::{Md5, Sha1, Sha256, hmac_sha256, md5, sha1, sha256};
pub use util::{base64_decode, base64_encode, base64url_decode, base64url_encode, equal, random_bytes, random_fill, wipe};
