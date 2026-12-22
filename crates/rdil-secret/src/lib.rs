//! A small secret (a password, a token) sealed with a key the platform keeps, so that what
//! an app stores on disk is useless without this device's own cooperation (DIL's
//! dil::secret, dil/support/dil_secret.h).
//!
//! ```text
//! Android   AES-256-GCM under a key generated inside AndroidKeyStore, which never leaves
//!           it. One key per key_name, made on first use. Needs API 23 and the dex
//!           (dil.DilSecret); without either, available() is false.
//! Windows   DPAPI (CryptProtectData), bound to the signed-in user, with key_name as
//!           additional entropy.
//! Linux     the Secret Service (the desktop's keyring), over D-Bus.
//! macOS     the Keychain: a generic password under the app's id; the blob is only its name.
//! elsewhere Not available.
//! ```
//!
//! What a sealed blob survives is the platform's rule: on Android an uninstall, "clear
//! data" or a keystore reset destroys the key, and every blob sealed with it then fails to
//! open. An app has to treat a failed open as "ask the person again", never as corruption.
//!
//! One secret per key_name: where the blob is only a name for an entry the platform keeps
//! (the Linux keyring, the macOS Keychain), sealing a key_name again removes its earlier
//! entry, so an older blob for it no longer opens. Store the new blob in place of the old.
//!
//! Any thread. Not free (on Android a few JNI calls and a keystore round trip), so seal once
//! when the value changes, not per use.

#[cfg(target_os = "android")]
mod android;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod linux;

#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub use linux::{set_autostart, set_bus_address};

/// Whether this platform can seal here and now.
pub fn available() -> bool {
    imp::available()
}

/// An opaque blob to store; None when the platform could not do it.
pub fn seal(key_name: &str, plain: &[u8]) -> Option<Vec<u8>> {
    imp::seal(key_name, plain)
}

/// The inverse; None when the blob is not one this device's key sealed.
pub fn open(key_name: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    imp::open(key_name, sealed)
}

#[cfg(target_os = "android")]
use android as imp;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
use linux as imp;

#[cfg(windows)]
mod imp {
    pub fn available() -> bool {
        true
    }
    pub fn seal(key_name: &str, plain: &[u8]) -> Option<Vec<u8>> {
        rdil_sys::dpapi::seal(key_name.as_bytes(), plain)
    }
    pub fn open(key_name: &str, sealed: &[u8]) -> Option<Vec<u8>> {
        rdil_sys::dpapi::open(key_name.as_bytes(), sealed)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    /// The bundle id, as DIL's service() ("dil" when nothing set it).
    fn service() -> String {
        let id = rdil_sys::identity::app_id();
        if id.is_empty() { "dil".to_string() } else { id }
    }
    pub fn available() -> bool {
        true
    }
    pub fn seal(key_name: &str, plain: &[u8]) -> Option<Vec<u8>> {
        rdil_sys::macos::keychain::seal(&service(), key_name, plain).map(String::into_bytes)
    }
    pub fn open(key_name: &str, sealed: &[u8]) -> Option<Vec<u8>> {
        rdil_sys::macos::keychain::open(&service(), key_name, std::str::from_utf8(sealed).ok()?)
    }
}

#[cfg(not(any(target_os = "android", target_os = "linux", windows, target_os = "macos")))]
mod imp {
    pub fn available() -> bool {
        false
    }
    pub fn seal(_: &str, _: &[u8]) -> Option<Vec<u8>> {
        None
    }
    pub fn open(_: &str, _: &[u8]) -> Option<Vec<u8>> {
        None
    }
}
