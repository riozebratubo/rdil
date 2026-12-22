//! A VideoToolbox picture drawn into a target (D92 stage 4; DIL's dil_video_videotoolbox.mm),
//! a part of [`Gpu`]: the CVPixelBuffer's planes made Metal textures through CoreVideo's
//! texture cache (no copy), and a small shader -- dil_video_vaapi.cpp's, in Metal's language
//! -- that converts the colours, turns the picture and tone-maps HDR, drawn in a command
//! buffer of its own committed before the frame's.
//!
//! The planes' textures and the pixel buffer are held until that command buffer has
//! completed (looked at on the next call and when the Gpu goes): no completion handler,
//! which would be an Objective-C block.

use super::{Gpu, Id, Pool, Sel, TexId, class, new_object, ns_string, objc_msgSend, release, string_of};
// (Sel and objc_msgSend: what the parent's msg! names)
use core::ffi::c_void;
use core::ptr::null_mut;

type CVPixelBufferRef = *mut c_void;
type CVMetalTextureCacheRef = *mut c_void;
type CVMetalTextureRef = *mut c_void;

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVMetalTextureCacheCreate(alloc: *const c_void, attrs: *const c_void, dev: Id, tex_attrs: *const c_void, out: *mut CVMetalTextureCacheRef) -> i32;
    fn CVMetalTextureCacheCreateTextureFromImage(alloc: *const c_void, cache: CVMetalTextureCacheRef, image: CVPixelBufferRef, attrs: *const c_void, format: usize, w: usize, h: usize, plane: usize, out: *mut CVMetalTextureRef) -> i32;
    fn CVMetalTextureCacheFlush(cache: CVMetalTextureCacheRef, options: u64);
    fn CVMetalTextureGetTexture(t: CVMetalTextureRef) -> Id;
    fn CVPixelBufferGetPixelFormatType(pb: CVPixelBufferRef) -> u32;
    fn CVPixelBufferGetWidthOfPlane(pb: CVPixelBufferRef, plane: usize) -> usize;
    fn CVPixelBufferGetHeightOfPlane(pb: CVPixelBufferRef, plane: usize) -> usize;
    fn CVPixelBufferRetain(pb: CVPixelBufferRef) -> CVPixelBufferRef;
    fn CVPixelBufferRelease(pb: CVPixelBufferRef);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    (s[0] as u32) << 24 | (s[1] as u32) << 16 | (s[2] as u32) << 8 | s[3] as u32
}
/// kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange / FullRange, and the 10-bit pair
const NV12_VIDEO: u32 = fourcc(b"420v");
const NV12_FULL: u32 = fourcc(b"420f");
const P010_VIDEO: u32 = fourcc(b"x420");
const P010_FULL: u32 = fourcc(b"xf20");

const MTL_PIXEL_FORMAT_R8_UNORM: usize = 10;
const MTL_PIXEL_FORMAT_RG8_UNORM: usize = 30;
const MTL_PIXEL_FORMAT_R16_UNORM: usize = 20;
const MTL_PIXEL_FORMAT_RG16_UNORM: usize = 60;
const MTL_PIXEL_FORMAT_BGRA8_UNORM: usize = 80;
const MTL_PRIMITIVE_TYPE_TRIANGLE_STRIP: usize = 4;
const MTL_LOAD_ACTION_DONT_CARE: usize = 0;
const MTL_STORE_ACTION_STORE: usize = 1;
/// MTLCommandBufferStatusCompleted, Error
const STATUS_COMPLETED: usize = 4;
const STATUS_ERROR: usize = 5;

/// The shader's constants: (turn column 0, turn column 1, space, full, transfer, pad).
pub const PARAMS_BYTES: usize = 32;

const SHADER: &str = r#"
#include <metal_stdlib>
using namespace metal;
struct Params { float2x2 turn; int space; int full; int transfer; int pad; };
struct VOut { float4 pos [[position]]; float2 uv; };
vertex VOut rdil_video_v(uint vid [[vertex_id]], constant Params& p [[buffer(0)]])
{
    float2 q = float2(float((vid & 1) * 2) - 1.0, float(vid & 2) - 1.0);
    VOut o;
    o.uv  = (p.turn * q) * 0.5 + 0.5;
    o.pos = float4(q.x, -q.y, 0.0, 1.0);
    return o;
}
float3 pq(float3 e)
{
    const float m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875;
    float3 p = pow(max(e, float3(0.0)), float3(1.0 / m2));
    return pow(max(p - c1, float3(0.0)) / (c2 - c3 * p), float3(1.0 / m1)) * 10000.0 / 203.0;
}
float3 hlg(float3 e)
{
    const float a = 0.17883277, b = 0.28466892, c = 0.55991073;
    float3 s = mix(e * e / 3.0, (exp((e - c) / a) + b) / 12.0, step(0.5, e));
    return pow(s, float3(1.2)) * 1000.0 / 203.0;
}
float3 tone(float3 c)
{
    const float peak = 1000.0 / 203.0;
    c = max(float3x3(float3(1.6605, -0.1246, -0.0182), float3(-0.5876, 1.1329, -0.1006), float3(-0.0728, -0.0083, 1.1187)) * c, float3(0.0));
    c = c * (1.0 + c / (peak * peak)) / (1.0 + c);
    return mix(12.92 * c, 1.055 * pow(c, float3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}
fragment float4 rdil_video_f(VOut in [[stage_in]], texture2d<float> ty [[texture(0)]], texture2d<float> tuv [[texture(1)]],
                             sampler s [[sampler(0)]], constant Params& p [[buffer(0)]])
{
    float y = ty.sample(s, in.uv).r;
    float2 uv = tuv.sample(s, in.uv).rg - float2(0.5);
    if (p.full == 0) { y = (y - 16.0 / 255.0) * 255.0 / 219.0; uv *= 255.0 / 224.0; }
    float kr = p.space == 0 ? 0.299 : p.space == 1 ? 0.2126 : 0.2627;
    float kb = p.space == 0 ? 0.114 : p.space == 1 ? 0.0722 : 0.0593;
    float kg = 1.0 - kr - kb;
    float3 rgb = float3(y + (2.0 - 2.0 * kr) * uv.y,
                        y - (kb * (2.0 - 2.0 * kb) * uv.x + kr * (2.0 - 2.0 * kr) * uv.y) / kg,
                        y + (2.0 - 2.0 * kb) * uv.x);
    if (p.transfer == 1) rgb = tone(pq(rgb));
    else if (p.transfer == 2) rgb = tone(hlg(rgb));
    return float4(clamp(rgb, 0.0, 1.0), 1.0);
}
"#;

/// What the video draws keep: made the first time, freed with the Gpu.
pub(super) struct State {
    pipe: Id,
    cache: CVMetalTextureCacheRef,
    failed: bool,
    /// command buffers in flight, with the two plane textures and the pixel buffer each uses
    held: Vec<(Id, [CVMetalTextureRef; 2], CVPixelBufferRef)>,
}

impl Default for State {
    fn default() -> State {
        State { pipe: null_mut(), cache: null_mut(), failed: false, held: Vec::new() }
    }
}

impl State {
    /// Lets go of what the completed command buffers held (all of it with `all`).
    fn release_done(&mut self, all: bool) {
        self.held.retain(|(cb, planes, pb)| {
            let st = msg!(usize; *cb, "status");
            if !all && st != STATUS_COMPLETED && st != STATUS_ERROR {
                return true;
            }
            if all && st != STATUS_COMPLETED && st != STATUS_ERROR {
                msg!((); *cb, "waitUntilCompleted");
            }
            unsafe {
                for p in planes {
                    CFRelease(*p);
                }
                CVPixelBufferRelease(*pb);
            }
            release(*cb);
            false
        });
    }

    pub(super) fn free(&mut self) {
        self.release_done(true);
        release(self.pipe);
        self.pipe = null_mut();
        if !self.cache.is_null() {
            unsafe { CFRelease(self.cache) };
            self.cache = null_mut();
        }
    }
}

impl Gpu {
    fn video_ready(&mut self) -> bool {
        if self.video.failed {
            return false;
        }
        if !self.video.pipe.is_null() && !self.video.cache.is_null() {
            return true;
        }
        let _pool = Pool::new();
        let mut err: Id = null_mut();
        let lib = msg!(Id; self.dev, "newLibraryWithSource:options:error:", ns_string(SHADER) => Id, null_mut::<c_void>() => Id, &mut err => *mut Id);
        if lib.is_null() {
            self.failure = Some(format!("the video shader: {}", if err.is_null() { "did not compile".to_string() } else { string_of(msg!(Id; err, "localizedDescription")) }));
            self.video.failed = true;
            return false;
        }
        let v = msg!(Id; lib, "newFunctionWithName:", ns_string("rdil_video_v") => Id);
        let f = msg!(Id; lib, "newFunctionWithName:", ns_string("rdil_video_f") => Id);
        release(lib);
        let pd = new_object(c"MTLRenderPipelineDescriptor");
        msg!((); pd, "setVertexFunction:", v => Id);
        msg!((); pd, "setFragmentFunction:", f => Id);
        let a = msg!(Id; msg!(Id; pd, "colorAttachments"), "objectAtIndexedSubscript:", 0 => usize);
        msg!((); a, "setPixelFormat:", MTL_PIXEL_FORMAT_BGRA8_UNORM => usize);
        let mut err: Id = null_mut();
        let p = if v.is_null() || f.is_null() { null_mut() } else { msg!(Id; self.dev, "newRenderPipelineStateWithDescriptor:error:", pd => Id, &mut err => *mut Id) };
        release(pd);
        release(v);
        release(f);
        let mut cache: CVMetalTextureCacheRef = null_mut();
        let made = unsafe { CVMetalTextureCacheCreate(null_mut(), null_mut(), self.dev, null_mut(), &mut cache) } == 0;
        if p.is_null() || !made {
            release(p);
            if made {
                unsafe { CFRelease(cache) };
            }
            self.failure = Some("the video pipeline or texture cache was refused".into());
            self.video.failed = true;
            return false;
        }
        self.video.pipe = p;
        self.video.cache = cache;
        true
    }

    /// Draws a VideoToolbox picture (`pb`, a CVPixelBuffer of NV12 or P010) into `target`
    /// (a render target), in a command buffer committed now, after the pending uploads and
    /// before the frame's. `params`: the shader's constants. False when the picture is in
    /// another format, or anything is refused: the caller decodes on the CPU then.
    ///
    /// # Safety
    /// `pb` is a live CVPixelBufferRef (it is retained here for as long as the GPU reads it).
    pub unsafe fn draw_pixel_buffer(&mut self, target: TexId, pb: *mut c_void, params: &[u8; PARAMS_BYTES]) -> bool {
        self.video.release_done(false);
        let Some(t) = self.texs.get(target) else { return false };
        if pb.is_null() || !t.render_target || t.format != MTL_PIXEL_FORMAT_BGRA8_UNORM {
            return false;
        }
        let (tobj, tw, th) = (t.obj, t.w, t.h);
        let fmt = unsafe { CVPixelBufferGetPixelFormatType(pb) };
        let ten = fmt == P010_VIDEO || fmt == P010_FULL;
        if !ten && fmt != NV12_VIDEO && fmt != NV12_FULL {
            return false;
        }
        if !self.video_ready() {
            return false;
        }
        let _pool = Pool::new();
        let formats = if ten { [MTL_PIXEL_FORMAT_R16_UNORM, MTL_PIXEL_FORMAT_RG16_UNORM] } else { [MTL_PIXEL_FORMAT_R8_UNORM, MTL_PIXEL_FORMAT_RG8_UNORM] };
        let mut planes: [CVMetalTextureRef; 2] = [null_mut(); 2];
        for (i, p) in planes.iter_mut().enumerate() {
            let (w, h) = unsafe { (CVPixelBufferGetWidthOfPlane(pb, i), CVPixelBufferGetHeightOfPlane(pb, i)) };
            if unsafe { CVMetalTextureCacheCreateTextureFromImage(null_mut(), self.video.cache, pb, null_mut(), formats[i], w, h, i, p) } != 0 {
                *p = null_mut();
            }
        }
        let cb = if planes.iter().all(|p| !p.is_null()) {
            self.flush_uploads();
            self.new_command_buffer()
        } else {
            null_mut()
        };
        if cb.is_null() {
            for p in planes.iter().filter(|p| !p.is_null()) {
                unsafe { CFRelease(*p) };
            }
            return false;
        }
        let rp = msg!(Id; class(c"MTLRenderPassDescriptor"), "renderPassDescriptor");
        let ca = msg!(Id; msg!(Id; rp, "colorAttachments"), "objectAtIndexedSubscript:", 0 => usize);
        msg!((); ca, "setTexture:", tobj => Id);
        msg!((); ca, "setLoadAction:", MTL_LOAD_ACTION_DONT_CARE => usize);
        msg!((); ca, "setStoreAction:", MTL_STORE_ACTION_STORE => usize);
        let e = msg!(Id; cb, "renderCommandEncoderWithDescriptor:", rp => Id);
        if e.is_null() {
            for p in planes {
                unsafe { CFRelease(p) };
            }
            release(cb);
            return false;
        }
        msg!((); e, "setViewport:", super::MtlViewport { x: 0.0, y: 0.0, w: tw as f64, h: th as f64, near: 0.0, far: 1.0 } => super::MtlViewport);
        msg!((); e, "setRenderPipelineState:", self.video.pipe => Id);
        msg!((); e, "setVertexBytes:length:atIndex:", params.as_ptr().cast::<c_void>() => *const c_void, PARAMS_BYTES => usize, 0usize => usize);
        msg!((); e, "setFragmentBytes:length:atIndex:", params.as_ptr().cast::<c_void>() => *const c_void, PARAMS_BYTES => usize, 0usize => usize);
        for (i, p) in planes.iter().enumerate() {
            msg!((); e, "setFragmentTexture:atIndex:", unsafe { CVMetalTextureGetTexture(*p) } => Id, i => usize);
        }
        msg!((); e, "setFragmentSamplerState:atIndex:", self.samplers[super::Smp::Linear as usize] => Id, 0usize => usize);
        msg!((); e, "drawPrimitives:vertexStart:vertexCount:", MTL_PRIMITIVE_TYPE_TRIANGLE_STRIP => usize, 0usize => usize, 4usize => usize);
        msg!((); e, "endEncoding");
        msg!((); cb, "commit");
        self.set_last(cb);
        let pb = unsafe { CVPixelBufferRetain(pb) };
        self.video.held.push((cb, planes, pb));
        unsafe { CVMetalTextureCacheFlush(self.video.cache, 0) };
        true
    }
}
