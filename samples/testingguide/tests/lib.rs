//! What the tests drive: the app's own modules (its source files, as DIL's tests compile
//! src/*.cpp again) and its screen, compiled with reflection.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

#[path = "../app.rs"]
pub mod app;
#[path = "../rates.rs"]
pub mod rates;
#[path = "../split.rs"]
pub mod split;
