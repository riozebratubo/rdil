//! The app's own code (DIL's src/): each file is the Rust of its C++ twin, under the same
//! name in src/. The screens reach it as crate::app::bridge and crate::app::habit_store.

#[path = "src/days.rs"]
pub mod days;
#[allow(dead_code)]
#[path = "src/habit_store.rs"]
pub mod habit_store;
#[path = "src/bridge.rs"]
pub mod bridge;
