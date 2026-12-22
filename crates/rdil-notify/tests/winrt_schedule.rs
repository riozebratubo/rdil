//! The toast path through WinRT's raw ABI, with nothing shown: a silent toast scheduled a
//! year out under a test app id, read back off the schedule, taken off again, and the
//! registration removed. (DIL checked its backend by hand; this drives every interface
//! the backend calls but Show.)

#![cfg(windows)]

use rdil_notify::win32;
use rdil_sys::winrt::Toasts;

#[test]
fn a_scheduled_toast_goes_on_and_off_the_schedule() {
    win32::configure("rdil.notify.test", "rdil notify test");
    win32::ensure_registered();
    struct Gone;
    impl Drop for Gone {
        fn drop(&mut self) {
            win32::unregister();
        }
    }
    let _gone = Gone;
    let t = Toasts::new("DIL.rdil.notify.test");
    t.unschedule("");
    let n = rdil_notify::Notification { title: "test".into(), body: "never shown".into(), silent: true, ..Default::default() };
    let xml = rdil_notify::toast_xml(&n, &win32::tap_uri(7, "p"));
    let year = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 + 365 * 86_400_000;
    let r = t.schedule(&xml, "7", "dil", &[year, year + 60_000]);
    assert_eq!(r, Ok(()));
    assert_eq!(t.scheduled(), vec!["7".to_string(), "7".to_string()]);
    t.unschedule("7");
    assert!(t.scheduled().is_empty());
    assert!(t.setting().is_some(), "a notifier for the id");
    // a URI carries this install's key, which the registry now holds
    let key = win32::tap_key();
    assert_eq!(key.len(), 32);
    assert!(win32::tap_uri(7, "a b").ends_with(&format!("&p=a%20b&k={key}")));
}
