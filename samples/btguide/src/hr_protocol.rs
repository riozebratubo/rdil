//! The Bluetooth SIG's Heart Rate profile: the UUIDs and the bytes, nothing else (DIL's
//! src/hr_protocol.h/.cpp). Pure functions, no rdil_bt and no screen, so a test feeds them
//! bytes and checks what comes out (docs/BLUETOOTH.md, "Receiving data").

// Short UUIDs: rdil_bt reads "180d" as the base UUID's 0000180d-0000-1000-8000-00805f9b34fb.
pub const HEART_RATE_SERVICE: &str = "180d";
/// notify: the beats
pub const MEASUREMENT: &str = "2a37";
/// read: chest, wrist, ...
pub const BODY_LOCATION: &str = "2a38";
/// write: 0x01 resets energy expended
pub const CONTROL_POINT: &str = "2a39";
pub const BATTERY_SERVICE: &str = "180f";
/// read (and often notify): 0..100
pub const BATTERY_LEVEL: &str = "2a19";
pub const DEVICE_INFO_SERVICE: &str = "180a";
/// read: UTF-8 text
pub const MANUFACTURER_NAME: &str = "2a29";
/// Generic Access, on every BLE device
pub const GAP_SERVICE: &str = "1800";
/// read: the device's own name
pub const GAP_DEVICE_NAME: &str = "2a00";

/// One Heart Rate Measurement notification, decoded.
#[derive(Clone, Debug, PartialEq)]
pub struct HeartRate {
    /// false: too short to be one
    pub ok: bool,
    pub bpm: i32,
    pub contact_supported: bool,
    /// meaningful only when contact_supported
    pub contact: bool,
    /// -1: not in this notification
    pub energy_kj: i32,
    /// beat-to-beat intervals, in milliseconds
    pub rr_ms: Vec<i32>,
}

impl Default for HeartRate {
    fn default() -> HeartRate {
        HeartRate { ok: false, bpm: 0, contact_supported: false, contact: false, energy_kj: -1, rr_ms: Vec::new() }
    }
}

fn u8_at(b: &[u8], i: usize) -> i32 {
    b[i] as i32
}

/// little-endian, as GATT is
fn u16_at(b: &[u8], i: usize) -> i32 {
    u8_at(b, i) | (u8_at(b, i + 1) << 8)
}

/// Flags, then the value, then what the flags say follows:
///   bit 0      the heart rate is a uint16 (else a uint8)
///   bits 1-2   sensor contact: bit 2 "supported", bit 1 "detected"
///   bit 3      energy expended follows, uint16 kJ
///   bit 4      RR intervals follow, uint16 each in 1/1024 s, to the end
pub fn parse_heart_rate(b: &[u8]) -> HeartRate {
    let mut hr = HeartRate::default();
    if b.len() < 2 {
        return hr;
    }
    let flags = u8_at(b, 0);
    let mut i = 1;
    if flags & 0x01 != 0 {
        if b.len() < 3 {
            return hr;
        }
        hr.bpm = u16_at(b, i);
        i += 2;
    } else {
        hr.bpm = u8_at(b, i);
        i += 1;
    }
    hr.contact_supported = (flags & 0x04) != 0;
    hr.contact = (flags & 0x02) != 0;
    if flags & 0x08 != 0 {
        if i + 2 > b.len() {
            return hr;
        }
        hr.energy_kj = u16_at(b, i);
        i += 2;
    }
    if flags & 0x10 != 0 {
        while i + 2 <= b.len() {
            hr.rr_ms.push(u16_at(b, i) * 1000 / 1024);
            i += 2;
        }
    }
    hr.ok = true;
    hr
}

/// 0x2A38's one byte: "chest", "wrist", ... ("" for a value the spec does not name).
pub fn body_location_name(code: i32) -> &'static str {
    match code {
        0 => "other",
        1 => "chest",
        2 => "wrist",
        3 => "finger",
        4 => "hand",
        5 => "ear lobe",
        6 => "foot",
        _ => "",
    }
}

/// The bytes a test (or the preview's fake strap) sends: the inverse of parse_heart_rate().
pub fn encode_heart_rate(bpm: i32, contact: bool, rr_ms: &[i32]) -> Vec<u8> {
    let flags = 0x04 | if contact { 0x02 } else { 0 } | if rr_ms.is_empty() { 0 } else { 0x10 };
    let mut b = vec![flags as u8, (bpm & 0xff) as u8];
    for ms in rr_ms {
        let v = ms * 1024 / 1000;
        b.push((v & 0xff) as u8);
        b.push(((v >> 8) & 0xff) as u8);
    }
    b
}
