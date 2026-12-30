// (a target with no operating system: the standard library is there, with a platform that
// does nothing behind it, and has to be asked for by name)
#![cfg_attr(target_os = "none", feature(restricted_std))]
//! Picture codecs (DIL's dil_image_kind, dil_inflate, dil_png, dil_jpeg, dil_gif, dil_webp,
//! dil_heif; and the writers: dil_deflate, dil_encode), rewritten in Rust (D14, Q-R4.2).
//!
//! Written rather than pulled in, for DIL's reason: the same bytes have to decode to the
//! same pixels on the build machine (rdilc, which picks between embedding pixels and the
//! file) and on the device. Each codec is its own module, so an app links only the ones it
//! calls.
//!
//! Every decoder returns `Err(why)` with words meant for whoever wrote the `.dil`, the same
//! words DIL's give.

#[cfg(feature = "image-avif")]
pub mod avif;
pub mod deflate;
pub mod encode;
pub mod frames;
pub mod gif;
#[cfg(feature = "image-heic")]
pub mod heic;
pub mod heif;
pub mod inflate;
pub mod jpeg;
pub mod kind;
pub mod png;
pub mod webp;
#[cfg(feature = "image-webp")]
mod webp_lossless;
#[cfg(feature = "image-webp")]
mod webp_lossy;
#[cfg(feature = "image-webp")]
mod webp_tables;

pub use kind::{ImageKind, image_kind, image_kind_name};
