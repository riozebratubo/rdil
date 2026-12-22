//! rdil-secret on this machine: seal and open round trip, and what must not open. DPAPI on
//! Windows; on Linux against a mock Secret Service on a private dbus-daemon (DIL's
//! linux_services_test: its keyring cases are here too); the Mac's login Keychain as it is
//! (run on the macOS VM, 2026-12-15).
//!
//!   cargo test -p rdil-secret

mod common;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod linux_keyring;

#[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
#[test]
fn round_trips() {
    assert_eq!(common::round_trips(), None);
}

#[cfg(not(all(target_os = "linux", not(target_os = "android"))))]
#[test]
fn refusals() {
    assert_eq!(common::refusals(), None);
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod linux {
    use super::common;
    use super::linux_keyring::{Daemon, Keyring};
    use std::sync::{Mutex, MutexGuard};

    /// The client is process-wide (one bus address): one test at a time.
    static ONE: Mutex<()> = Mutex::new(());

    fn keyring() -> Option<(MutexGuard<'static, ()>, Keyring)> {
        let lock = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(k) = Keyring::start() else {
            eprintln!("SKIPPED: dbus-daemon / the mock keyring could not be started");
            return None;
        };
        rdil_sys::identity::set_app_id("org.dil.test.app");
        rdil_secret::set_bus_address(Some(&k.daemon.address));
        rdil_secret::set_autostart(false);
        Some((lock, k))
    }

    #[test]
    fn round_trips() {
        let Some((_one, k)) = keyring() else { return };
        assert_eq!(common::round_trips(), None);
        assert!(k.state().saw("OpenSession plain"));
    }

    #[test]
    fn refusals() {
        let Some((_one, _k)) = keyring() else { return };
        assert_eq!(common::refusals(), None);
        assert!(rdil_secret::open("rdil-test-a", b"dilsecret1:deadbeef").is_none());
    }

    // DIL's secrets_seal_and_open_through_the_keyring, its locked half: the prompt is
    // answered, then it works, for a seal and for an open.
    #[test]
    fn a_locked_keyring_is_unlocked_through_its_prompt() {
        let Some((_one, k)) = keyring() else { return };
        k.state().locked = true;
        let sealed = rdil_secret::seal("token2", b"pw2").expect("sealed once the prompt answered");
        assert!(k.state().prompts >= 1);
        k.state().locked = true;
        assert_eq!(rdil_secret::open("token2", &sealed).as_deref(), Some(&b"pw2"[..]));
        assert!(k.state().prompts >= 2);
    }

    // DIL's sealing_again_replaces_the_old_keyring_item: one item per key name, the old blob
    // stops opening, other names are left alone.
    #[test]
    fn sealing_again_replaces_the_old_keyring_item() {
        let Some((_one, k)) = keyring() else { return };
        let first = rdil_secret::seal("rekey", b"old").unwrap();
        let other = rdil_secret::seal("keep", b"kept").unwrap();
        let second = rdil_secret::seal("rekey", b"new").unwrap();
        assert_ne!(first, second);
        assert!(rdil_secret::open("rekey", &first).is_none());
        assert_eq!(rdil_secret::open("rekey", &second).as_deref(), Some(&b"new"[..]));
        assert_eq!(rdil_secret::open("keep", &other).as_deref(), Some(&b"kept"[..]));
        let live = k.state().items.values().filter(|i| !i.deleted && i.attrs.get("key").map(String::as_str) == Some("rekey")).count();
        assert_eq!(live, 1);
    }

    // DIL's secrets_unavailable_without_a_keyring: a bus nobody serves secrets on.
    #[test]
    fn secrets_unavailable_without_a_keyring() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(bare) = Daemon::start() else {
            eprintln!("SKIPPED: dbus-daemon could not be started");
            return;
        };
        rdil_sys::identity::set_app_id("org.dil.test.nokeyring");
        rdil_secret::set_bus_address(Some(&bare.address));
        rdil_secret::set_autostart(false);
        assert!(!rdil_secret::available());
        assert!(rdil_secret::seal("k", b"v").is_none());
    }
}
