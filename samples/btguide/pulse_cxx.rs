//! The app's C++ (DIL's src/), finished by hand: dil2rdil's conversion left PulseLink's
//! methods and the bridge's statics to a person, so each file is written in Rust beside
//! its C++ twin's name. dil2rdil.diff keeps what changed from the conversion.

// what tests/ and the preview's fake strap use, beside the app's own calls
#![allow(dead_code)]

#[path = "src/hr_protocol.rs"]
pub mod hr_protocol;
#[path = "src/pulse_link.rs"]
pub mod pulse_link;
#[path = "src/device_store.rs"]
pub mod device_store;
#[path = "src/serial_link.rs"]
pub mod serial_link;
#[path = "src/pulse_bridge.rs"]
pub mod bridge;
