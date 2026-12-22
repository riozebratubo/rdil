//! Shader texts with one copy for every user (DECISIONS.md D15): rdilc translates them into
//! SPIR-V and MSL for `--spirv-builtins` / `--msl-builtins`, and rdil's GL backend compiles
//! the same text at run time, as DIL's dil_variant_glsl.h serves dilc and dil_gl.cpp.
//! Only `&'static str` constants: an app pays for the ones its backend names.
//!
//! And the Direct3D 11 bytecode (`d3d11`, DECISIONS.md D21): hlsl/rdil_d3d11.hlsl compiled
//! by fxc once and checked in, so building rdil needs no Windows SDK. The built-ins as
//! SPIR-V (`spirv`) and Metal source (`msl`) are checked in the same way: rdilc writes them
//! (tools/builtin-shaders/gen.py, which also holds them equal to what DIL's compiler writes).

#![no_std]

pub mod d3d11;
pub mod msl;
pub mod spirv;
pub mod variant_glsl;
