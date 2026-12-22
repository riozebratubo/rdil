//! The shader variants a layer is drawn back with (DIL's dil_layer_fx.cpp):
//! registered by what the compiler writes into a component that uses them, so an app with
//! none links none of their shaders. GLSL, and Direct3D 11 bytecode, SPIR-V and Metal source in a build with those backends.

use crate::draw::{Variant, VariantShader, register_variant_shader};
use rdil_shaders::variant_glsl as g;

const fn shaders(body: &'static str, d3d11: Option<&'static [u8]>, spirv: Option<&'static [u32]>, msl: (Option<&'static str>, Option<&'static str>)) -> VariantShader {
    VariantShader { glsl: Some(body), d3d11, spirv, msl: msl.0, msl_entry: msl.1 }
}

static ROUND_CLIP: VariantShader = shaders(g::ROUND_CLIP, crate::gpu::d3d11_code!(PS_ROUNDCLIP), crate::gpu::spirv_code!(ROUND_CLIP_FRAG), crate::gpu::msl_code!(MSL_ROUND_CLIP_FRAG, "dil_RoundClipFrag"));
static BLEND_SHADER: VariantShader = shaders(g::BLEND_SHADER, crate::gpu::d3d11_code!(PS_BLENDSHADER), crate::gpu::spirv_code!(BLEND_SHADER_FRAG), crate::gpu::msl_code!(MSL_BLEND_SHADER_FRAG, "dil_BlendShaderFrag"));
static COLOR_MATRIX: VariantShader = shaders(g::COLOR_MATRIX, crate::gpu::d3d11_code!(PS_COLORMATRIX), crate::gpu::spirv_code!(COLOR_MATRIX_FRAG), crate::gpu::msl_code!(MSL_COLOR_MATRIX_FRAG, "dil_ColorMatrixFrag"));
static OPACITY_MASK: VariantShader = shaders(g::OPACITY_MASK, crate::gpu::d3d11_code!(PS_OPACITYMASK), crate::gpu::spirv_code!(OPACITY_MASK_FRAG), crate::gpu::msl_code!(MSL_OPACITY_MASK_FRAG, "dil_OpacityMaskFrag"));
static INNER_SHADOW: VariantShader = shaders(g::INNER_SHADOW, crate::gpu::d3d11_code!(PS_INNERSHADOW), crate::gpu::spirv_code!(INNER_SHADOW_FRAG), crate::gpu::msl_code!(MSL_INNER_SHADOW_FRAG, "dil_InnerShadowFrag"));
static PATTERN: VariantShader = shaders(g::PATTERN, crate::gpu::d3d11_code!(PS_PATTERN), crate::gpu::spirv_code!(PATTERN_FRAG), crate::gpu::msl_code!(MSL_PATTERN_FRAG, "dil_PatternFrag"));

/// clipRadius's rounded-rectangle mask.
pub fn use_round_clip() {
    register_variant_shader(Variant::RoundClip, Some(&ROUND_CLIP));
}
/// A blend mode that reads the backdrop (the second texture).
pub fn use_blend_shader() {
    register_variant_shader(Variant::BlendShader, Some(&BLEND_SHADER));
}
pub fn use_color_matrix() {
    register_variant_shader(Variant::ColorMatrix, Some(&COLOR_MATRIX));
}
pub fn use_opacity_mask() {
    register_variant_shader(Variant::OpacityMask, Some(&OPACITY_MASK));
}
pub fn use_inner_shadow() {
    register_variant_shader(Variant::InnerShadow, Some(&INNER_SHADOW));
}
/// A Canvas pattern.
pub fn use_pattern() {
    register_variant_shader(Variant::Pattern, Some(&PATTERN));
}
