// DIL's tests/runtime-date/date-modern-test.cpp on the system's own zones (Windows'
// icu.dll; /usr/share/zoneinfo; Android's tzdata). The checks are in date/modern.rs.
//
//   cargo test -p rdil-text --test date_modern_system

/// Zones from the system: it may be of another tz release than node's, so a difference
/// from the oracle is reported and not counted.
const SYSTEM: bool = true;

#[path = "date/modern.rs"]
mod modern;

rdil_test::rdil_test_main!();
