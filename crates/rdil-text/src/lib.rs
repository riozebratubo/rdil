// (a target with no operating system: the standard library is there, with a platform that
// does nothing behind it, and has to be asked for by name)
#![cfg_attr(target_os = "none", feature(restricted_std))]
//! rdil-text: text without fonts (DIL's `dil_unicode`, `dil_normalize`, and later its line
//! breaking, bidi, collation, locales and dates).
//!
//! - [`unicode`]: full case mapping and simple case folding, grapheme clusters (UAX #29)
//! - [`normalize`]: NFC and NFD (UAX #15)
//! - [`tables`]: the generated data they run on
//!
//! Strings are UTF-8 and every index DIL's string functions take counts code points; in
//! Rust that is `&str` and `char` throughout.

pub mod bidi;
pub mod collate;
pub mod date;
pub mod dyntr;
pub mod everyday;
pub mod hyphen;
pub mod i18n;
pub mod linebreak;
pub mod locale;
pub mod locale_case;
pub mod normalize;
pub mod rich;
pub mod tables;
pub mod ucase;
pub mod unicode;
