// DIL's tests/runtime-date/date-modern-test.cpp on the bundled tzdata-mini (Android's
// tzdata format, TZif inside: what Android, Linux and macOS read). The checks are in
// date/modern.rs; date_modern_system.rs runs them on the system's own zones.
//
//   cargo test -p rdil-text --test date_modern

/// Zones from the bundle: a difference from node's ICU is a failure.
const SYSTEM: bool = false;

#[path = "date/modern.rs"]
mod modern;

rdil_test::rdil_test_main!();
