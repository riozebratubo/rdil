//! What the tests link of the app (DIL's btguide_ble library): the Heart Rate bytes and
//! PulseLink, the very files the app builds, without the screen or the bridge.

#[path = "../src/hr_protocol.rs"]
pub mod hr_protocol;
#[allow(dead_code)]
#[path = "../src/pulse_link.rs"]
pub mod pulse_link;
