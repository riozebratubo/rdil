# 13. Encryption and secrets: rdil::crypto and rdil::secret

**Modules:** `rdil-crypto` (random bytes, hashes, password hashing, encryption)
and `rdil-secret` (a small secret locked by the device's own key store).
**Switch them on:** the `crypto` and `secret` features; the code reaches them as
`rdil::crypto` and `rdil::secret`.

Two different jobs, often confused:

| you want to | use |
| --- | --- |
| remember a **token or password** the app needs, on this device only | `rdil::secret` |
| **encrypt the person's data** with a passphrase they choose, so it can be moved to another device or a server and still be unreadable | `rdil::crypto` |
| make a **random id**, or a **checksum** of some data | `rdil::crypto` |

All of it is Rust. Every call is safe from any thread. Bytes are carried as `&[u8]` and
`Vec<u8>`.

## Remembering a token: rdil::secret

A sign-in token should never sit in a settings file in plain text. Seal it
with a key the device keeps (Android's KeyStore, Windows' DPAPI, the macOS
Keychain, the Linux desktop keyring):

```rust
thread_local! {
    /// what you store: useless without this device
    static SEALED_TOKEN: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn remember(token: &str) {
    if rdil::secret::available() {
        if let Some(sealed) = rdil::secret::seal("api-token", token.as_bytes()) {
            SEALED_TOKEN.with_borrow_mut(|t| *t = sealed);
        }
    }
}

fn recall() -> String {
    let sealed = SEALED_TOKEN.with_borrow(|t| t.clone());
    match rdil::secret::open("api-token", &sealed) {
        Some(plain) => String::from_utf8(plain).unwrap_or_default(),
        None => String::new(), // treat as "sign in again", never as corruption
    }
}
```

The sealed blob can be stored anywhere (a `persist property`, a file).
**It only opens on this device, for this install**: uninstalling the app or
clearing its data destroys the key, and then `open()` fails. That is the
point. Your app must handle it by asking the person to sign in again.

## Random bytes and ids

```rust
fn new_id() -> String {
    // 16 random bytes from the operating system, written as text: "q3N1fA0b..."
    rdil::crypto::base64url_encode(&rdil::crypto::random_bytes(16))
}
```

Never use `rand()` for anything secret: it is predictable.
`rdil::crypto::random_bytes` is the operating system's secure generator.

## Hashes: a fingerprint of some data

A hash turns any amount of data into a short fixed-size fingerprint. The same
data always gives the same fingerprint; any change gives a different one.

```rust
fn same_file_contents(a: &[u8], b: &[u8]) -> bool {
    rdil::crypto::sha256(a) == rdil::crypto::sha256(b) // 32 bytes each
}
```

`sha256()` and `blake2b()` are the hashes; `hmac_sha256(key, data)` is a hash
only someone with `key` can make, for checking a message was not changed.

**Do not hash passwords with these.** They are fast on purpose, which makes
guessing passwords fast too. For passwords, see the next section.

## Encrypting with a passphrase

The recipe, in three steps:

1. **Turn the passphrase into a key** with `argon2id`. It is slow and uses
   memory *on purpose*, so an attacker cannot try millions of guesses. It needs
   a **salt**: 16 random bytes, made once and stored next to the data (it is
   not secret).
2. **Encrypt** with `aes256gcm_seal`, using the key and a fresh random
   **nonce** (12 bytes) every time. Store the nonce with the result (not
   secret either).
3. **Decrypt** with `aes256gcm_open`. It fails if the passphrase is wrong *or*
   if a single byte of the data was changed — you never get back damaged data
   by mistake.

```rust
use rdil::crypto as c;

// Step 1: passphrase + salt -> 32-byte key. Takes a noticeable moment: do it once.
fn make_key(passphrase: &str, salt: &[u8]) -> Vec<u8> {
    let p = c::Argon2Params::default(); // 3 passes, 64 MiB: a sensible default
    c::argon2id(passphrase.as_bytes(), salt, &p, c::KEY_SIZE, &[], &[])
}

// Step 2: what you store is nonce + sealed data.
fn encrypt(key: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
    let nonce = c::random_bytes(c::GCM_NONCE_SIZE);
    let sealed = c::aes256gcm_seal(key, &nonce, &[], plain)?;
    Some([nonce, sealed].concat())
}

// Step 3: None for a wrong key or damaged data.
fn decrypt(key: &[u8], stored: &[u8]) -> Option<Vec<u8>> {
    if stored.len() < c::GCM_NONCE_SIZE + c::GCM_TAG_SIZE {
        return None;
    }
    let (nonce, sealed) = stored.split_at(c::GCM_NONCE_SIZE);
    c::aes256gcm_open(key, nonce, &[], sealed)
}

fn example() {
    let salt = c::random_bytes(16);                  // stored next to the data
    let mut key = make_key("correct horse battery staple", &salt);
    let boxed = encrypt(&key, b"my diary").unwrap_or_default();

    if let Some(back) = decrypt(&key, &boxed) {
        println!("{}", String::from_utf8_lossy(&back)); // "my diary"
    }
    c::wipe(&mut key);                               // forget the key when done
}
```

- **Never reuse a nonce with the same key.** Making a new random one for every
  `encrypt` (as above) is enough.
- The empty `&[]` is the "additional data": bytes that are not secret but must
  not be changed, such as a record's id. Pass the same on both sides.
- Running Argon2id on the frame thread freezes the screen for a moment: do it
  on a thread of your own and hand the key back with a poster (see
  [Talking to Rust](06-talking-to-cpp.md#4-work-on-another-thread-a-poster)).
- Encrypted bytes are not text. To put them in JSON or a file name, write them
  with `base64url_encode()` and read them back with `base64url_decode()`.

## Why this is safe to rely on

The code is portable Rust with no dependence on the system's crypto library,
so data encrypted on Windows opens on Android and the other way round, byte
for byte. It uses the processor's AES instructions where there are some, and a
constant-time path elsewhere. `tests/runtime-crypto` checks every function
against the published RFC and NIST test vectors.

## Going further

- [rdil::crypto and rdil::secret reference](../REFERENCE.md#keeping-data-secret-rdil_crypto-and-rdil_secret)

## Next

[14. Bluetooth](14-bluetooth.md)
