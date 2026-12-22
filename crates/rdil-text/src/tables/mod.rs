//! Generated tables. Each file is written by a script in `tools/unicode/` from the same
//! Unicode / CLDR data DIL's generator read, and the script checks the numbers equal DIL's
//! generated header (DECISIONS.md D13). Do not edit them: run the script again.
//!
//! Each table is its own module, so a program that never names one links none of it.

pub mod bidi;
pub mod coll;
pub mod hyph;
pub mod collate_root;
pub mod linebreak;
pub mod loc;
pub mod normalize;
pub mod regex_props;
pub mod relative_builtin;
pub mod unicode;
