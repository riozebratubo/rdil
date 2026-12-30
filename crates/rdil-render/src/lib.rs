// (a target with no operating system: the standard library is there, with a platform that
// does nothing behind it, and has to be asked for by name)
#![cfg_attr(target_os = "none", feature(restricted_std))]
//! rdil's renderer, CPU side (DIL's dil/render).
//!
//! So far: `truetype` (stb_truetype, re-written: fonts, outlines, the anti-aliasing
//! rasteriser, SDF glyphs) and `rect_pack` (stb_rect_pack, the atlas packer), both checked
//! byte for byte against DIL's stb by `tools/font-parity` (DECISIONS.md D16).

// DIL's arithmetic as written: `!(x < y)` is how it lets a NaN through or stops it, the
// ternary clamps keep C's NaN behaviour, and index loops follow the C they mirror.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::manual_clamp, clippy::needless_range_loop)]

pub mod box_shadow;
pub mod color_matrix;
pub mod draw;
pub mod font;
pub mod gpu;
pub mod gradient;
pub mod layer_fx;
pub mod msvc_sort;
pub mod path;
pub mod rect_pack;
pub mod truetype;
