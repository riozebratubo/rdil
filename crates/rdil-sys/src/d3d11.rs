//! Direct3D 11, DXGI and DirectComposition, for rdil's Windows backend (DIL's
//! dil_d3d11.cpp): only the calls that backend makes.
//!
//! Hand-written COM. Nothing here is written from memory and trusted:
//! `tools/com-layout/d3d11_check.py` compares every constant, struct size, interface id
//! and vtable slot in this file with what the compiler says of the Windows SDK's headers
//! (the slots through `tools/com-layout/layout.ps1`'s d3d11.txt).
//!
//! The surface is safe. Direct3D checks what it is handed and refuses what is wrong, with
//! three exceptions this module closes itself: memory it is told to read (initial data,
//! `update`, shader code: every length is checked against the slice), a box outside a
//! texture in a copy or an update (checked against the textures' own descriptions), and
//! mapped memory (never handed out: `write_buffer` copies in, `read_rows` lends rows).
//! The objects hold raw COM pointers, so none of them is `Send` or `Sync`: a device's
//! context is used on the thread that made it.
#![allow(non_upper_case_globals, clippy::too_many_arguments)]

use core::ffi::{CStr, c_char, c_void};
use core::ptr::{null, null_mut};

/// Video decoded on a device beside the renderer's (rdil-video).
#[path = "d3d11_video.rs"]
pub mod video;

/// A COM result: negative is a failure.
pub type Hresult = i32;
type Obj = *mut c_void;

/// A window handle, as the host has it (an HWND's value).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hwnd(pub isize);

type RawHwnd = *mut c_void;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const IID_IDXGIDevice: Guid = Guid(0x54EC_77FA, 0x1377, 0x44E6, [0x8C, 0x32, 0x88, 0xFD, 0x5F, 0x44, 0xC8, 0x4C]);
const IID_IDXGIFactory2: Guid = Guid(0x50C8_3A1C, 0xE072, 0x4C48, [0x87, 0xB0, 0x36, 0x30, 0xFA, 0x36, 0xA6, 0xD0]);
const IID_ID3D11Texture2D: Guid = Guid(0x6F15_AAF2, 0xD208, 0x4E89, [0x9A, 0xB4, 0x48, 0x95, 0x35, 0xD3, 0x4F, 0x9C]);
const IID_ID3D11DeviceContext1: Guid = Guid(0xBB2C_6FAA, 0xB5FB, 0x4082, [0x8E, 0x6B, 0x38, 0x8B, 0x8C, 0xFA, 0x90, 0xE1]);
const IID_IDCompositionDevice: Guid = Guid(0xC37E_A93A, 0xE7AA, 0x450D, [0xB1, 0x6F, 0x97, 0x46, 0xCB, 0x04, 0x07, 0xF3]);
const IID_IDXGISwapChain2: Guid = Guid(0xA8BE_2AC4, 0x199F, 0x4946, [0xB3, 0x31, 0x79, 0x59, 0x9F, 0xB9, 0x8D, 0xE7]);

// ---- constants, named as the headers name them ----
pub const D3D_DRIVER_TYPE_HARDWARE: u32 = 1;
pub const D3D_DRIVER_TYPE_WARP: u32 = 5;
pub const D3D_FEATURE_LEVEL_10_0: u32 = 0xA000;
pub const D3D_FEATURE_LEVEL_10_1: u32 = 0xA100;
pub const D3D_FEATURE_LEVEL_11_0: u32 = 0xB000;
pub const D3D_FEATURE_LEVEL_11_1: u32 = 0xB100;
pub const D3D11_CREATE_DEVICE_BGRA_SUPPORT: u32 = 0x20;
pub const D3D11_SDK_VERSION: u32 = 7;
pub const DXGI_FORMAT_UNKNOWN: u32 = 0;
pub const DXGI_FORMAT_R32G32_FLOAT: u32 = 16;
pub const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
pub const DXGI_FORMAT_R32_UINT: u32 = 42;
pub const DXGI_FORMAT_D24_UNORM_S8_UINT: u32 = 45;
pub const DXGI_FORMAT_R8_UNORM: u32 = 61;
pub const DXGI_FORMAT_B8G8R8A8_UNORM: u32 = 87;
pub const D3D11_USAGE_DEFAULT: u32 = 0;
pub const D3D11_USAGE_IMMUTABLE: u32 = 1;
pub const D3D11_USAGE_DYNAMIC: u32 = 2;
pub const D3D11_USAGE_STAGING: u32 = 3;
pub const D3D11_BIND_VERTEX_BUFFER: u32 = 0x1;
pub const D3D11_BIND_INDEX_BUFFER: u32 = 0x2;
pub const D3D11_BIND_CONSTANT_BUFFER: u32 = 0x4;
pub const D3D11_BIND_SHADER_RESOURCE: u32 = 0x8;
pub const D3D11_BIND_RENDER_TARGET: u32 = 0x20;
pub const D3D11_BIND_DEPTH_STENCIL: u32 = 0x40;
pub const D3D11_CPU_ACCESS_WRITE: u32 = 0x1_0000;
pub const D3D11_CPU_ACCESS_READ: u32 = 0x2_0000;
pub const D3D11_RESOURCE_MISC_GENERATE_MIPS: u32 = 0x1;
pub const D3D11_MAP_READ: u32 = 1;
pub const D3D11_MAP_WRITE_DISCARD: u32 = 4;
pub const D3D11_BLEND_ZERO: u32 = 1;
pub const D3D11_BLEND_ONE: u32 = 2;
pub const D3D11_BLEND_INV_SRC_COLOR: u32 = 4;
pub const D3D11_BLEND_SRC_ALPHA: u32 = 5;
pub const D3D11_BLEND_INV_SRC_ALPHA: u32 = 6;
pub const D3D11_BLEND_DEST_ALPHA: u32 = 7;
pub const D3D11_BLEND_INV_DEST_ALPHA: u32 = 8;
pub const D3D11_BLEND_DEST_COLOR: u32 = 9;
pub const D3D11_BLEND_INV_SRC1_COLOR: u32 = 17;
pub const D3D11_BLEND_OP_ADD: u32 = 1;
pub const D3D11_BLEND_OP_MAX: u32 = 5;
pub const D3D11_COLOR_WRITE_ENABLE_ALL: u32 = 15;
pub const D3D11_STENCIL_OP_KEEP: u32 = 1;
pub const D3D11_STENCIL_OP_ZERO: u32 = 2;
pub const D3D11_STENCIL_OP_INVERT: u32 = 6;
pub const D3D11_STENCIL_OP_INCR: u32 = 7;
pub const D3D11_STENCIL_OP_DECR: u32 = 8;
pub const D3D11_COMPARISON_EQUAL: u32 = 3;
pub const D3D11_COMPARISON_NOT_EQUAL: u32 = 6;
pub const D3D11_COMPARISON_ALWAYS: u32 = 8;
pub const D3D11_FILL_SOLID: u32 = 3;
pub const D3D11_CULL_NONE: u32 = 1;
pub const D3D11_FILTER_MIN_MAG_MIP_POINT: u32 = 0;
pub const D3D11_FILTER_MIN_MAG_MIP_LINEAR: u32 = 0x15;
pub const D3D11_TEXTURE_ADDRESS_CLAMP: u32 = 3;
pub const D3D11_FLOAT32_MAX: f32 = 3.402_823_5e38;
pub const D3D11_INPUT_PER_VERTEX_DATA: u32 = 0;
pub const D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST: u32 = 4;
pub const D3D11_CLEAR_STENCIL: u32 = 2;
pub const DXGI_USAGE_RENDER_TARGET_OUTPUT: u32 = 0x20;
pub const DXGI_SCALING_STRETCH: u32 = 0;
pub const DXGI_SCALING_NONE: u32 = 1;
pub const DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL: u32 = 3;
pub const DXGI_ALPHA_MODE_PREMULTIPLIED: u32 = 1;
pub const DXGI_ALPHA_MODE_IGNORE: u32 = 3;
pub const DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT: u32 = 64;
pub const DXGI_MWA_NO_WINDOW_CHANGES: u32 = 1;
pub const DXGI_MWA_NO_ALT_ENTER: u32 = 2;
pub const DXGI_STATUS_OCCLUDED: u32 = 0x087A_0001;
pub const DXGI_ERROR_DEVICE_REMOVED: u32 = 0x887A_0005;
pub const DXGI_ERROR_DEVICE_RESET: u32 = 0x887A_0007;

/// E_INVALIDARG, as an [`Hresult`].
pub const E_INVALIDARG: Hresult = 0x8007_0057_u32 as i32;

/// E_FAIL.
pub const E_FAIL: Hresult = 0x8000_4005_u32 as i32;

// ---- vtable slots (SLOT_<Interface>_<Method>) ----
const SLOT_IUnknown_QueryInterface: usize = 0;
const SLOT_IUnknown_AddRef: usize = 1;
const SLOT_IUnknown_Release: usize = 2;
const SLOT_ID3D11Device_CreateBuffer: usize = 3;
const SLOT_ID3D11Device_CreateTexture2D: usize = 5;
const SLOT_ID3D11Device_CreateShaderResourceView: usize = 7;
const SLOT_ID3D11Device_CreateRenderTargetView: usize = 9;
const SLOT_ID3D11Device_CreateDepthStencilView: usize = 10;
const SLOT_ID3D11Device_CreateInputLayout: usize = 11;
const SLOT_ID3D11Device_CreateVertexShader: usize = 12;
const SLOT_ID3D11Device_CreatePixelShader: usize = 15;
const SLOT_ID3D11Device_CreateBlendState: usize = 20;
const SLOT_ID3D11Device_CreateDepthStencilState: usize = 21;
const SLOT_ID3D11Device_CreateRasterizerState: usize = 22;
const SLOT_ID3D11Device_CreateSamplerState: usize = 23;
const SLOT_ID3D11Device_GetDeviceRemovedReason: usize = 39;
const SLOT_ID3D11DeviceContext1_VSSetConstantBuffers: usize = 7;
const SLOT_ID3D11DeviceContext1_PSSetShaderResources: usize = 8;
const SLOT_ID3D11DeviceContext1_PSSetShader: usize = 9;
const SLOT_ID3D11DeviceContext1_PSSetSamplers: usize = 10;
const SLOT_ID3D11DeviceContext1_VSSetShader: usize = 11;
const SLOT_ID3D11DeviceContext1_DrawIndexed: usize = 12;
const SLOT_ID3D11DeviceContext1_Draw: usize = 13;
const SLOT_ID3D11DeviceContext1_Map: usize = 14;
const SLOT_ID3D11DeviceContext1_Unmap: usize = 15;
const SLOT_ID3D11DeviceContext1_PSSetConstantBuffers: usize = 16;
const SLOT_ID3D11DeviceContext1_IASetInputLayout: usize = 17;
const SLOT_ID3D11DeviceContext1_IASetVertexBuffers: usize = 18;
const SLOT_ID3D11DeviceContext1_IASetIndexBuffer: usize = 19;
const SLOT_ID3D11DeviceContext1_IASetPrimitiveTopology: usize = 24;
const SLOT_ID3D11DeviceContext1_OMSetRenderTargets: usize = 33;
const SLOT_ID3D11DeviceContext1_OMSetBlendState: usize = 35;
const SLOT_ID3D11DeviceContext1_OMSetDepthStencilState: usize = 36;
const SLOT_ID3D11DeviceContext1_RSSetState: usize = 43;
const SLOT_ID3D11DeviceContext1_RSSetViewports: usize = 44;
const SLOT_ID3D11DeviceContext1_RSSetScissorRects: usize = 45;
const SLOT_ID3D11DeviceContext1_CopySubresourceRegion: usize = 46;
const SLOT_ID3D11DeviceContext1_CopyResource: usize = 47;
const SLOT_ID3D11DeviceContext1_UpdateSubresource: usize = 48;
const SLOT_ID3D11DeviceContext1_ClearRenderTargetView: usize = 50;
const SLOT_ID3D11DeviceContext1_ClearDepthStencilView: usize = 53;
const SLOT_ID3D11DeviceContext1_GenerateMips: usize = 54;
const SLOT_ID3D11DeviceContext1_ClearView: usize = 132;
const SLOT_ID3D11Texture2D_GetDesc: usize = 10;
const SLOT_ID3D11RenderTargetView_GetResource: usize = 7;
const SLOT_IDXGIDevice_GetAdapter: usize = 7;
const SLOT_IDXGIAdapter_GetParent: usize = 6;
const SLOT_IDXGIAdapter_GetDesc: usize = 8;
const SLOT_IDXGIFactory2_MakeWindowAssociation: usize = 8;
const SLOT_IDXGIFactory2_CreateSwapChainForHwnd: usize = 15;
const SLOT_IDXGIFactory2_CreateSwapChainForComposition: usize = 24;
const SLOT_IDXGISwapChain1_Present: usize = 8;
const SLOT_IDXGISwapChain1_GetBuffer: usize = 9;
const SLOT_IDXGISwapChain1_ResizeBuffers: usize = 13;
const SLOT_IDXGISwapChain1_Present1: usize = 22;
const SLOT_IDXGISwapChain2_SetMaximumFrameLatency: usize = 31;
const SLOT_IDXGISwapChain2_GetFrameLatencyWaitableObject: usize = 33;
const SLOT_IDCompositionDevice_Commit: usize = 3;
const SLOT_IDCompositionDevice_CreateTargetForHwnd: usize = 6;
const SLOT_IDCompositionDevice_CreateVisual: usize = 7;
const SLOT_IDCompositionTarget_SetRoot: usize = 3;
const SLOT_IDCompositionVisual_SetContent: usize = 15;

// ---- the structs, laid out as the headers lay them out ----
const SIZE_D3D11_TEXTURE2D_DESC: usize = 44;
const SIZE_D3D11_BUFFER_DESC: usize = 24;
const SIZE_D3D11_SUBRESOURCE_DATA: usize = 16;
const SIZE_D3D11_MAPPED_SUBRESOURCE: usize = 16;
const SIZE_D3D11_BOX: usize = 24;
const SIZE_D3D11_VIEWPORT: usize = 24;
const SIZE_D3D11_INPUT_ELEMENT_DESC: usize = 32;
const SIZE_D3D11_BLEND_DESC: usize = 264;
const SIZE_D3D11_DEPTH_STENCIL_DESC: usize = 52;
const SIZE_D3D11_RASTERIZER_DESC: usize = 40;
const SIZE_D3D11_SAMPLER_DESC: usize = 52;
const SIZE_DXGI_SWAP_CHAIN_DESC1: usize = 48;
const SIZE_DXGI_PRESENT_PARAMETERS: usize = 32;
const SIZE_DXGI_ADAPTER_DESC: usize = 304;
const SIZE_RECT: usize = 16;

/// D3D11_TEXTURE2D_DESC.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Texture2dDesc {
    pub width: u32,
    pub height: u32,
    /// 0 asks for the whole chain
    pub mip_levels: u32,
    pub array_size: u32,
    pub format: u32,
    pub sample_count: u32,
    pub sample_quality: u32,
    pub usage: u32,
    pub bind_flags: u32,
    pub cpu_access_flags: u32,
    pub misc_flags: u32,
}

impl Texture2dDesc {
    /// One level, one sample, `usage` DEFAULT: what nearly every texture of rdil's is.
    pub fn new(width: u32, height: u32, format: u32, bind_flags: u32) -> Texture2dDesc {
        Texture2dDesc { width, height, mip_levels: 1, array_size: 1, format, sample_count: 1, sample_quality: 0, usage: D3D11_USAGE_DEFAULT, bind_flags, cpu_access_flags: 0, misc_flags: 0 }
    }
}

#[repr(C)]
struct BufferDesc {
    byte_width: u32,
    usage: u32,
    bind_flags: u32,
    cpu_access_flags: u32,
    misc_flags: u32,
    structure_byte_stride: u32,
}

#[repr(C)]
struct SubresourceData {
    sys_mem: *const c_void,
    pitch: u32,
    slice_pitch: u32,
}

#[repr(C)]
struct MappedSubresource {
    data: *mut c_void,
    row_pitch: u32,
    depth_pitch: u32,
}

#[repr(C)]
struct D3dBox {
    left: u32,
    top: u32,
    front: u32,
    right: u32,
    bottom: u32,
    back: u32,
}

#[repr(C)]
struct Viewport {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    min_depth: f32,
    max_depth: f32,
}

/// RECT: left, top, right, bottom.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
struct InputElementDesc {
    semantic_name: *const c_char,
    semantic_index: u32,
    format: u32,
    input_slot: u32,
    aligned_byte_offset: u32,
    input_slot_class: u32,
    instance_data_step_rate: u32,
}

/// One vertex attribute of an input layout, per vertex, from slot 0.
#[derive(Clone, Copy, Debug)]
pub struct InputElement<'a> {
    pub semantic: &'a CStr,
    pub format: u32,
    pub offset: u32,
}

/// D3D11_RENDER_TARGET_BLEND_DESC: what one render target blends with.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlendDesc {
    /// BOOL
    pub enable: i32,
    pub src: u32,
    pub dest: u32,
    pub op: u32,
    pub src_alpha: u32,
    pub dest_alpha: u32,
    pub op_alpha: u32,
    pub write_mask: u8,
}

#[repr(C)]
struct BlendDescRaw {
    alpha_to_coverage: i32,
    independent: i32,
    rt: [BlendDesc; 8],
}

/// D3D11_DEPTH_STENCILOP_DESC.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StencilOpDesc {
    pub fail_op: u32,
    pub depth_fail_op: u32,
    pub pass_op: u32,
    pub func: u32,
}

/// D3D11_DEPTH_STENCIL_DESC.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DepthStencilDesc {
    /// BOOL
    pub depth_enable: i32,
    pub depth_write_mask: u32,
    pub depth_func: u32,
    /// BOOL
    pub stencil_enable: i32,
    pub stencil_read_mask: u8,
    pub stencil_write_mask: u8,
    pub front: StencilOpDesc,
    pub back: StencilOpDesc,
}

#[repr(C)]
struct RasterizerDesc {
    fill_mode: u32,
    cull_mode: u32,
    front_ccw: i32,
    depth_bias: i32,
    depth_bias_clamp: f32,
    slope_scaled_depth_bias: f32,
    depth_clip_enable: i32,
    scissor_enable: i32,
    multisample_enable: i32,
    antialiased_line_enable: i32,
}

#[repr(C)]
struct SamplerDesc {
    filter: u32,
    address_u: u32,
    address_v: u32,
    address_w: u32,
    mip_lod_bias: f32,
    max_anisotropy: u32,
    comparison_func: u32,
    border_color: [f32; 4],
    min_lod: f32,
    max_lod: f32,
}

#[repr(C)]
struct SwapChainDesc1 {
    width: u32,
    height: u32,
    format: u32,
    stereo: i32,
    sample_count: u32,
    sample_quality: u32,
    buffer_usage: u32,
    buffer_count: u32,
    scaling: u32,
    swap_effect: u32,
    alpha_mode: u32,
    flags: u32,
}

#[repr(C)]
struct PresentParameters {
    dirty_rects_count: u32,
    dirty_rects: *const Rect,
    scroll_rect: *const Rect,
    scroll_offset: *const c_void,
}

#[repr(C)]
struct AdapterDesc {
    description: [u16; 128],
    ids: [u32; 4],
    memory: [usize; 3],
    luid: [u32; 2],
}

const _: () = {
    assert!(size_of::<Texture2dDesc>() == SIZE_D3D11_TEXTURE2D_DESC);
    assert!(size_of::<BufferDesc>() == SIZE_D3D11_BUFFER_DESC);
    assert!(size_of::<SubresourceData>() == SIZE_D3D11_SUBRESOURCE_DATA);
    assert!(size_of::<MappedSubresource>() == SIZE_D3D11_MAPPED_SUBRESOURCE);
    assert!(size_of::<D3dBox>() == SIZE_D3D11_BOX);
    assert!(size_of::<Viewport>() == SIZE_D3D11_VIEWPORT);
    assert!(size_of::<InputElementDesc>() == SIZE_D3D11_INPUT_ELEMENT_DESC);
    assert!(size_of::<BlendDescRaw>() == SIZE_D3D11_BLEND_DESC);
    assert!(size_of::<DepthStencilDesc>() == SIZE_D3D11_DEPTH_STENCIL_DESC);
    assert!(size_of::<RasterizerDesc>() == SIZE_D3D11_RASTERIZER_DESC);
    assert!(size_of::<SamplerDesc>() == SIZE_D3D11_SAMPLER_DESC);
    assert!(size_of::<SwapChainDesc1>() == SIZE_DXGI_SWAP_CHAIN_DESC1);
    assert!(size_of::<PresentParameters>() == SIZE_DXGI_PRESENT_PARAMETERS);
    assert!(size_of::<AdapterDesc>() == SIZE_DXGI_ADAPTER_DESC);
    assert!(size_of::<Rect>() == SIZE_RECT);
};

#[link(name = "d3d11")]
unsafe extern "system" {
    fn D3D11CreateDevice(adapter: Obj, driver_type: u32, software: *mut c_void, flags: u32, levels: *const u32, level_count: u32, sdk: u32, device: *mut Obj, got: *mut u32, context: *mut Obj) -> Hresult;
}

#[link(name = "dcomp")]
unsafe extern "system" {
    fn DCompositionCreateDevice(dxgi_device: Obj, iid: *const Guid, out: *mut Obj) -> Hresult;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(h: *mut c_void) -> i32;
    fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
}

/// The method in slot `i` of a COM object's vtable, as the function type `F`.
///
/// # Safety
/// `obj` is a live COM object whose slot `i` has the signature `F`.
unsafe fn slot<F: Copy>(obj: Obj, i: usize) -> F {
    // SAFETY: a COM object starts with a pointer to its vtable, an array of function
    // pointers; the caller vouches for the slot and its type.
    unsafe {
        let vt = *(obj as *const *const *const c_void);
        core::mem::transmute_copy::<*const c_void, F>(&*vt.add(i))
    }
}

/// A COM reference: one count held, given back when it goes.
struct Com(Obj);

impl Com {
    /// What a creating call wrote: the reference, or the failure.
    fn made(hr: Hresult, p: Obj) -> Result<Com, Hresult> {
        if hr < 0 {
            Err(hr)
        } else if p.is_null() {
            Err(E_FAIL)
        } else {
            Ok(Com(p))
        }
    }

    fn query(&self, iid: &Guid) -> Result<Com, Hresult> {
        let mut out = null_mut();
        // SAFETY: IUnknown::QueryInterface on a live object.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(self.0, SLOT_IUnknown_QueryInterface)(self.0, iid, &mut out) };
        Com::made(hr, out)
    }
}

impl Clone for Com {
    fn clone(&self) -> Com {
        // SAFETY: IUnknown::AddRef on a live object; the new count is this clone's.
        unsafe { slot::<unsafe extern "system" fn(Obj) -> u32>(self.0, SLOT_IUnknown_AddRef)(self.0) };
        Com(self.0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: IUnknown::Release, on the reference this holds.
        unsafe { slot::<unsafe extern "system" fn(Obj) -> u32>(self.0, SLOT_IUnknown_Release)(self.0) };
    }
}

macro_rules! com_types {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone)]
        pub struct $name(Com);
        impl $name {
            /// Whether both are the same object.
            pub fn same(&self, other: &$name) -> bool {
                self.0.0 == other.0.0
            }
        }
    )*};
}

com_types! {
    /// ID3D11Device.
    Device,
    /// ID3D11DeviceContext, the immediate one.
    Context,
    /// ID3D11Texture2D.
    Texture2d,
    /// ID3D11ShaderResourceView.
    ShaderResourceView,
    /// ID3D11RenderTargetView.
    RenderTargetView,
    /// ID3D11DepthStencilView.
    DepthStencilView,
    /// ID3D11VertexShader.
    VertexShader,
    /// ID3D11PixelShader.
    PixelShader,
    /// ID3D11InputLayout.
    InputLayout,
    /// ID3D11BlendState.
    BlendState,
    /// ID3D11DepthStencilState.
    DepthStencilState,
    /// ID3D11RasterizerState.
    RasterizerState,
    /// ID3D11SamplerState.
    SamplerState,
    /// IDXGIFactory2.
    Factory,
    /// IDXGISwapChain1.
    SwapChain,
}

/// ID3D11Buffer, and how many bytes it was made with.
#[derive(Clone)]
pub struct Buffer {
    com: Com,
    size: u32,
}

impl Buffer {
    pub fn size(&self) -> usize {
        self.size as usize
    }
}

fn raw<T>(o: Option<&T>, f: impl Fn(&T) -> Obj) -> Obj {
    o.map_or(null_mut(), f)
}

/// How many bytes a pixel of `format` takes, for the formats rdil moves pixels in.
fn bytes_per_pixel(format: u32) -> Option<usize> {
    match format {
        DXGI_FORMAT_R8_UNORM => Some(1),
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM => Some(4),
        _ => None,
    }
}

/// A made device: itself, its immediate context and the feature level it got.
pub struct MadeDevice {
    pub device: Device,
    pub context: Context,
    pub feature_level: u32,
}

/// A device made on one thread for another (DIL's start_device: made while the window,
/// the fonts and the first frame are). Taken once, by the thread that uses it from then on.
pub struct Handover(MadeDevice);

// SAFETY: (UNSAFE_LEDGER #7) an ID3D11Device is free-threaded; its immediate context is
// not, and is used by exactly one thread at a time here: the making thread lets go of it
// when it builds the Handover and never touches it again, and the taking thread uses it
// only after take(). Nothing else in the MadeDevice is shared.
unsafe impl Send for Handover {}

impl Handover {
    pub fn new(m: MadeDevice) -> Handover {
        Handover(m)
    }
    pub fn take(self) -> MadeDevice {
        self.0
    }
}

impl Device {
    /// D3D11CreateDevice on the default adapter: `driver_type` hardware or WARP, `levels`
    /// the feature levels to try, best first.
    pub fn create(driver_type: u32, flags: u32, levels: &[u32]) -> Result<MadeDevice, Hresult> {
        let (mut dev, mut ctx, mut got) = (null_mut(), null_mut(), 0u32);
        // SAFETY: the out pointers are locals; `levels` is as long as said.
        let hr = unsafe { D3D11CreateDevice(null_mut(), driver_type, null_mut(), flags, levels.as_ptr(), levels.len() as u32, D3D11_SDK_VERSION, &mut dev, &mut got, &mut ctx) };
        // (both wrapped before either is looked at, so a half-made pair is released)
        let dev = Com::made(hr, dev);
        let ctx = Com::made(hr, ctx);
        Ok(MadeDevice { device: Device(dev?), context: Context(ctx?), feature_level: got })
    }

    /// Whether a hardware device could be made on the default adapter now, asked without
    /// making one: with no device asked back, D3D11CreateDevice only answers (S_FALSE
    /// when it could).
    pub fn hardware_available(flags: u32, levels: &[u32]) -> bool {
        // SAFETY: no out pointer is given, so nothing is written; `levels` is as long as said.
        let hr = unsafe { D3D11CreateDevice(null_mut(), D3D_DRIVER_TYPE_HARDWARE, null_mut(), flags, levels.as_ptr(), levels.len() as u32, D3D11_SDK_VERSION, null_mut(), null_mut(), null_mut()) };
        hr >= 0
    }

    fn adapter(&self) -> Result<Com, Hresult> {
        let dxgi = self.0.query(&IID_IDXGIDevice)?;
        let mut out = null_mut();
        // SAFETY: IDXGIDevice::GetAdapter on the interface just asked for.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj) -> Hresult>(dxgi.0, SLOT_IDXGIDevice_GetAdapter)(dxgi.0, &mut out) };
        Com::made(hr, out)
    }

    /// The factory of the adapter this device is on: what makes its swap chains.
    pub fn factory(&self) -> Result<Factory, Hresult> {
        let adapter = self.adapter()?;
        let mut out = null_mut();
        // SAFETY: IDXGIObject::GetParent on a live adapter, asking for IDXGIFactory2.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(adapter.0, SLOT_IDXGIAdapter_GetParent)(adapter.0, &IID_IDXGIFactory2, &mut out) };
        Com::made(hr, out).map(Factory)
    }

    /// The adapter's name, as the system describes it.
    pub fn adapter_name(&self) -> Option<String> {
        let adapter = self.adapter().ok()?;
        let mut d = AdapterDesc { description: [0; 128], ids: [0; 4], memory: [0; 3], luid: [0; 2] };
        // SAFETY: IDXGIAdapter::GetDesc fills the struct it is given.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut AdapterDesc) -> Hresult>(adapter.0, SLOT_IDXGIAdapter_GetDesc)(adapter.0, &mut d) };
        if hr < 0 {
            return None;
        }
        let n = d.description.iter().position(|&c| c == 0).unwrap_or(128);
        Some(String::from_utf16_lossy(&d.description[..n]))
    }

    /// S_OK while the device is there; why it went, once it has.
    pub fn removed_reason(&self) -> Hresult {
        // SAFETY: ID3D11Device::GetDeviceRemovedReason takes nothing.
        unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(self.0.0, SLOT_ID3D11Device_GetDeviceRemovedReason)(self.0.0) }
    }

    /// A dynamic buffer the CPU writes (`Context::write_buffer`), `size` bytes.
    pub fn create_dynamic_buffer(&self, size: u32, bind_flags: u32) -> Result<Buffer, Hresult> {
        let d = BufferDesc { byte_width: size, usage: D3D11_USAGE_DYNAMIC, bind_flags, cpu_access_flags: D3D11_CPU_ACCESS_WRITE, misc_flags: 0, structure_byte_stride: 0 };
        let mut out = null_mut();
        // SAFETY: ID3D11Device::CreateBuffer with a description and no initial data.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const BufferDesc, *const SubresourceData, *mut Obj) -> Hresult>(self.0.0, SLOT_ID3D11Device_CreateBuffer)(self.0.0, &d, null(), &mut out) };
        Com::made(hr, out).map(|com| Buffer { com, size })
    }

    /// A texture; `initial` its pixels and their row pitch, for one of a single level in
    /// a format rdil moves pixels in. E_INVALIDARG when the pixels are too few.
    pub fn create_texture2d(&self, d: &Texture2dDesc, initial: Option<(&[u8], u32)>) -> Result<Texture2d, Hresult> {
        let mut sr = SubresourceData { sys_mem: null(), pitch: 0, slice_pitch: 0 };
        if let Some((pixels, pitch)) = initial {
            let Some(bpp) = bytes_per_pixel(d.format) else {
                return Err(E_INVALIDARG);
            };
            let row = d.width as usize * bpp;
            let need = (d.height as usize).saturating_sub(1).saturating_mul(pitch as usize).saturating_add(row);
            if d.mip_levels != 1 || d.array_size != 1 || d.width == 0 || d.height == 0 || (pitch as usize) < row || pixels.len() < need {
                return Err(E_INVALIDARG);
            }
            sr.sys_mem = pixels.as_ptr().cast();
            sr.pitch = pitch;
        }
        let mut out = null_mut();
        // SAFETY: ID3D11Device::CreateTexture2D; the initial data, when given, was checked
        // above to cover every row Direct3D reads, and is only read during the call.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Texture2dDesc, *const SubresourceData, *mut Obj) -> Hresult>(self.0.0, SLOT_ID3D11Device_CreateTexture2D)(self.0.0, d, if initial.is_some() { &sr } else { null() }, &mut out) };
        Com::made(hr, out).map(Texture2d)
    }

    fn create_view(&self, slot_no: usize, tex: &Texture2d) -> Result<Com, Hresult> {
        let mut out = null_mut();
        // SAFETY: Create{ShaderResource,RenderTarget,DepthStencil}View share this shape:
        // the resource, no description (the texture's own), the view.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const c_void, *mut Obj) -> Hresult>(self.0.0, slot_no)(self.0.0, tex.0.0, null(), &mut out) };
        Com::made(hr, out)
    }

    pub fn create_shader_resource_view(&self, tex: &Texture2d) -> Result<ShaderResourceView, Hresult> {
        self.create_view(SLOT_ID3D11Device_CreateShaderResourceView, tex).map(ShaderResourceView)
    }

    pub fn create_render_target_view(&self, tex: &Texture2d) -> Result<RenderTargetView, Hresult> {
        self.create_view(SLOT_ID3D11Device_CreateRenderTargetView, tex).map(RenderTargetView)
    }

    pub fn create_depth_stencil_view(&self, tex: &Texture2d) -> Result<DepthStencilView, Hresult> {
        self.create_view(SLOT_ID3D11Device_CreateDepthStencilView, tex).map(DepthStencilView)
    }

    /// The layout of a vertex for the vertex shader `vs_code` is the bytecode of.
    pub fn create_input_layout(&self, elements: &[InputElement], vs_code: &[u8]) -> Result<InputLayout, Hresult> {
        let el: Vec<InputElementDesc> = elements
            .iter()
            .map(|e| InputElementDesc { semantic_name: e.semantic.as_ptr(), semantic_index: 0, format: e.format, input_slot: 0, aligned_byte_offset: e.offset, input_slot_class: D3D11_INPUT_PER_VERTEX_DATA, instance_data_step_rate: 0 })
            .collect();
        let mut out = null_mut();
        // SAFETY: ID3D11Device::CreateInputLayout; the names are C strings that outlive
        // the call, the counts are the slices' own.
        let hr = unsafe {
            slot::<unsafe extern "system" fn(Obj, *const InputElementDesc, u32, *const c_void, usize, *mut Obj) -> Hresult>(self.0.0, SLOT_ID3D11Device_CreateInputLayout)(
                self.0.0,
                el.as_ptr(),
                el.len() as u32,
                vs_code.as_ptr().cast(),
                vs_code.len(),
                &mut out,
            )
        };
        Com::made(hr, out).map(InputLayout)
    }

    fn create_shader(&self, slot_no: usize, code: &[u8]) -> Result<Com, Hresult> {
        let mut out = null_mut();
        // SAFETY: Create{Vertex,Pixel}Shader: the bytecode and its length, no class
        // linkage. Direct3D checks the blob's own hash and size before it reads it.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const c_void, usize, Obj, *mut Obj) -> Hresult>(self.0.0, slot_no)(self.0.0, code.as_ptr().cast(), code.len(), null_mut(), &mut out) };
        Com::made(hr, out)
    }

    pub fn create_vertex_shader(&self, code: &[u8]) -> Result<VertexShader, Hresult> {
        self.create_shader(SLOT_ID3D11Device_CreateVertexShader, code).map(VertexShader)
    }

    pub fn create_pixel_shader(&self, code: &[u8]) -> Result<PixelShader, Hresult> {
        self.create_shader(SLOT_ID3D11Device_CreatePixelShader, code).map(PixelShader)
    }

    /// A blend state for the first render target, the same for all.
    pub fn create_blend_state(&self, rt0: &BlendDesc) -> Result<BlendState, Hresult> {
        let mut d = BlendDescRaw { alpha_to_coverage: 0, independent: 0, rt: [BlendDesc::default(); 8] };
        d.rt[0] = *rt0;
        let mut out = null_mut();
        // SAFETY: ID3D11Device::CreateBlendState reads the description.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const BlendDescRaw, *mut Obj) -> Hresult>(self.0.0, SLOT_ID3D11Device_CreateBlendState)(self.0.0, &d, &mut out) };
        Com::made(hr, out).map(BlendState)
    }

    pub fn create_depth_stencil_state(&self, d: &DepthStencilDesc) -> Result<DepthStencilState, Hresult> {
        let mut out = null_mut();
        // SAFETY: ID3D11Device::CreateDepthStencilState reads the description.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const DepthStencilDesc, *mut Obj) -> Hresult>(self.0.0, SLOT_ID3D11Device_CreateDepthStencilState)(self.0.0, d, &mut out) };
        Com::made(hr, out).map(DepthStencilState)
    }

    /// Solid, nothing culled, depth clipped; the scissor on or off.
    pub fn create_rasterizer_state(&self, scissor: bool) -> Result<RasterizerState, Hresult> {
        let d = RasterizerDesc {
            fill_mode: D3D11_FILL_SOLID,
            cull_mode: D3D11_CULL_NONE,
            front_ccw: 0,
            depth_bias: 0,
            depth_bias_clamp: 0.0,
            slope_scaled_depth_bias: 0.0,
            depth_clip_enable: 1,
            scissor_enable: scissor as i32,
            multisample_enable: 0,
            antialiased_line_enable: 0,
        };
        let mut out = null_mut();
        // SAFETY: ID3D11Device::CreateRasterizerState reads the description.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const RasterizerDesc, *mut Obj) -> Hresult>(self.0.0, SLOT_ID3D11Device_CreateRasterizerState)(self.0.0, &d, &mut out) };
        Com::made(hr, out).map(RasterizerState)
    }

    /// A sampler clamped at the edges: `filter`, and mip levels up to `max_lod`.
    pub fn create_sampler_state(&self, filter: u32, max_lod: f32) -> Result<SamplerState, Hresult> {
        let d = SamplerDesc {
            filter,
            address_u: D3D11_TEXTURE_ADDRESS_CLAMP,
            address_v: D3D11_TEXTURE_ADDRESS_CLAMP,
            address_w: D3D11_TEXTURE_ADDRESS_CLAMP,
            mip_lod_bias: 0.0,
            max_anisotropy: 0,
            comparison_func: 0,
            border_color: [0.0; 4],
            min_lod: 0.0,
            max_lod,
        };
        let mut out = null_mut();
        // SAFETY: ID3D11Device::CreateSamplerState reads the description.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const SamplerDesc, *mut Obj) -> Hresult>(self.0.0, SLOT_ID3D11Device_CreateSamplerState)(self.0.0, &d, &mut out) };
        Com::made(hr, out).map(SamplerState)
    }
}

impl Texture2d {
    pub fn desc(&self) -> Texture2dDesc {
        let mut d = Texture2dDesc::default();
        // SAFETY: ID3D11Texture2D::GetDesc fills the struct it is given.
        unsafe { slot::<unsafe extern "system" fn(Obj, *mut Texture2dDesc)>(self.0.0, SLOT_ID3D11Texture2D_GetDesc)(self.0.0, &mut d) };
        d
    }
}

impl RenderTargetView {
    /// The texture this is a view of.
    pub fn texture(&self) -> Option<Texture2d> {
        let mut res = null_mut();
        // SAFETY: ID3D11View::GetResource writes one reference, which `Com` then owns.
        unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj)>(self.0.0, SLOT_ID3D11RenderTargetView_GetResource)(self.0.0, &mut res) };
        if res.is_null() {
            return None;
        }
        Com(res).query(&IID_ID3D11Texture2D).ok().map(Texture2d)
    }
}

type SetObjs = unsafe extern "system" fn(Obj, u32, u32, *const Obj);

impl Context {
    fn set_objs(&self, slot_no: usize, start: u32, objs: &[Obj]) {
        // SAFETY: {VS,PS}SetConstantBuffers, PSSetShaderResources and PSSetSamplers share
        // this shape: a start slot, a count and that many interface pointers (null
        // unbinds). The context keeps its own reference to each.
        unsafe { slot::<SetObjs>(self.0.0, slot_no)(self.0.0, start, objs.len() as u32, objs.as_ptr()) };
    }

    pub fn vs_set_constant_buffer(&self, at: u32, b: &Buffer) {
        self.set_objs(SLOT_ID3D11DeviceContext1_VSSetConstantBuffers, at, &[b.com.0]);
    }

    pub fn ps_set_constant_buffer(&self, at: u32, b: &Buffer) {
        self.set_objs(SLOT_ID3D11DeviceContext1_PSSetConstantBuffers, at, &[b.com.0]);
    }

    /// Binds up to four textures from slot `start`; None unbinds a slot.
    pub fn ps_set_shader_resources(&self, start: u32, views: &[Option<&ShaderResourceView>]) {
        let mut objs = [null_mut(); 4];
        let n = views.len().min(4);
        for (o, v) in objs.iter_mut().zip(views) {
            *o = raw(*v, |v| v.0.0);
        }
        self.set_objs(SLOT_ID3D11DeviceContext1_PSSetShaderResources, start, &objs[..n]);
    }

    pub fn ps_set_sampler(&self, at: u32, s: &SamplerState) {
        self.set_objs(SLOT_ID3D11DeviceContext1_PSSetSamplers, at, &[s.0.0]);
    }

    pub fn ps_set_shader(&self, ps: &PixelShader) {
        // SAFETY: ID3D11DeviceContext::PSSetShader with no class instances.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const Obj, u32)>(self.0.0, SLOT_ID3D11DeviceContext1_PSSetShader)(self.0.0, ps.0.0, null(), 0) };
    }

    pub fn vs_set_shader(&self, vs: &VertexShader) {
        // SAFETY: ID3D11DeviceContext::VSSetShader with no class instances.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const Obj, u32)>(self.0.0, SLOT_ID3D11DeviceContext1_VSSetShader)(self.0.0, vs.0.0, null(), 0) };
    }

    /// Indexed triangles. An index past the bound buffers reads zeros: Direct3D 11
    /// defines it.
    pub fn draw_indexed(&self, count: u32, start: u32, base_vertex: i32) {
        // SAFETY: ID3D11DeviceContext::DrawIndexed takes three numbers.
        unsafe { slot::<unsafe extern "system" fn(Obj, u32, u32, i32)>(self.0.0, SLOT_ID3D11DeviceContext1_DrawIndexed)(self.0.0, count, start, base_vertex) };
    }

    pub fn draw(&self, count: u32, start: u32) {
        // SAFETY: ID3D11DeviceContext::Draw takes two numbers.
        unsafe { slot::<unsafe extern "system" fn(Obj, u32, u32)>(self.0.0, SLOT_ID3D11DeviceContext1_Draw)(self.0.0, count, start) };
    }

    fn map(&self, res: Obj, how: u32) -> Option<MappedSubresource> {
        let mut m = MappedSubresource { data: null_mut(), row_pitch: 0, depth_pitch: 0 };
        // SAFETY: ID3D11DeviceContext::Map of subresource 0, filling the struct.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u32, u32, u32, *mut MappedSubresource) -> Hresult>(self.0.0, SLOT_ID3D11DeviceContext1_Map)(self.0.0, res, 0, how, 0, &mut m) };
        if hr < 0 || m.data.is_null() { None } else { Some(m) }
    }

    fn unmap(&self, res: Obj) {
        // SAFETY: ID3D11DeviceContext::Unmap of what map() mapped.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u32)>(self.0.0, SLOT_ID3D11DeviceContext1_Unmap)(self.0.0, res, 0) };
    }

    /// Replaces a dynamic buffer's contents with `data` (what is past its size is not
    /// written). False when it would not map.
    pub fn write_buffer(&self, b: &Buffer, data: &[u8]) -> bool {
        let Some(m) = self.map(b.com.0, D3D11_MAP_WRITE_DISCARD) else {
            return false;
        };
        let n = data.len().min(b.size as usize);
        // SAFETY: a mapped dynamic buffer is `size` writable bytes, the size it was made
        // with; `n` is no more than that nor than `data`.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), m.data.cast::<u8>(), n) };
        self.unmap(b.com.0);
        true
    }

    /// Lends each row of a staging texture's pixels, top first, to `f`. False when the
    /// texture would not map for reading or its format is not one rdil reads.
    pub fn read_rows(&self, tex: &Texture2d, mut f: impl FnMut(usize, &[u8])) -> bool {
        let d = tex.desc();
        let Some(bpp) = bytes_per_pixel(d.format) else {
            return false;
        };
        let Some(m) = self.map(tex.0.0, D3D11_MAP_READ) else {
            return false;
        };
        let row_len = d.width as usize * bpp;
        if (m.row_pitch as usize) >= row_len {
            for y in 0..d.height as usize {
                // SAFETY: a mapped texture is `height` rows, `row_pitch` bytes apart,
                // each at least width * bytes-per-pixel long (checked just above); the
                // slice is lent only for the call and the texture stays mapped across it.
                let row = unsafe { core::slice::from_raw_parts(m.data.cast::<u8>().add(y * m.row_pitch as usize), row_len) };
                f(y, row);
            }
        }
        self.unmap(tex.0.0);
        (m.row_pitch as usize) >= row_len
    }

    pub fn ia_set_input_layout(&self, l: &InputLayout) {
        // SAFETY: ID3D11DeviceContext::IASetInputLayout takes the layout.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj)>(self.0.0, SLOT_ID3D11DeviceContext1_IASetInputLayout)(self.0.0, l.0.0) };
    }

    pub fn ia_set_vertex_buffer(&self, b: &Buffer, stride: u32) {
        let offset = 0u32;
        // SAFETY: ID3D11DeviceContext::IASetVertexBuffers with one buffer, one stride,
        // one offset.
        unsafe { slot::<unsafe extern "system" fn(Obj, u32, u32, *const Obj, *const u32, *const u32)>(self.0.0, SLOT_ID3D11DeviceContext1_IASetVertexBuffers)(self.0.0, 0, 1, &b.com.0, &stride, &offset) };
    }

    /// 32-bit indices.
    pub fn ia_set_index_buffer(&self, b: &Buffer) {
        // SAFETY: ID3D11DeviceContext::IASetIndexBuffer: the buffer, a format, an offset.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u32, u32)>(self.0.0, SLOT_ID3D11DeviceContext1_IASetIndexBuffer)(self.0.0, b.com.0, DXGI_FORMAT_R32_UINT, 0) };
    }

    pub fn ia_set_triangle_list(&self) {
        // SAFETY: ID3D11DeviceContext::IASetPrimitiveTopology takes an enum.
        unsafe { slot::<unsafe extern "system" fn(Obj, u32)>(self.0.0, SLOT_ID3D11DeviceContext1_IASetPrimitiveTopology)(self.0.0, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST) };
    }

    /// One render target (or none) and its stencil (or none).
    pub fn om_set_render_target(&self, rtv: Option<&RenderTargetView>, dsv: Option<&DepthStencilView>) {
        let r = raw(rtv, |v| v.0.0);
        // SAFETY: ID3D11DeviceContext::OMSetRenderTargets: a count, that many views, the
        // depth-stencil view; none at all is a count of 0.
        unsafe { slot::<unsafe extern "system" fn(Obj, u32, *const Obj, Obj)>(self.0.0, SLOT_ID3D11DeviceContext1_OMSetRenderTargets)(self.0.0, if rtv.is_some() { 1 } else { 0 }, if rtv.is_some() { &r } else { null() }, raw(dsv, |v| v.0.0)) };
    }

    /// A blend state, with a factor of ones and every sample.
    pub fn om_set_blend_state(&self, s: &BlendState) {
        let factor = [1.0f32; 4];
        // SAFETY: ID3D11DeviceContext::OMSetBlendState: the state, four floats, a mask.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const f32, u32)>(self.0.0, SLOT_ID3D11DeviceContext1_OMSetBlendState)(self.0.0, s.0.0, factor.as_ptr(), 0xFFFF_FFFF) };
    }

    pub fn om_set_depth_stencil_state(&self, s: &DepthStencilState, stencil_ref: u32) {
        // SAFETY: ID3D11DeviceContext::OMSetDepthStencilState: the state and a number.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u32)>(self.0.0, SLOT_ID3D11DeviceContext1_OMSetDepthStencilState)(self.0.0, s.0.0, stencil_ref) };
    }

    pub fn rs_set_state(&self, s: &RasterizerState) {
        // SAFETY: ID3D11DeviceContext::RSSetState takes the state.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj)>(self.0.0, SLOT_ID3D11DeviceContext1_RSSetState)(self.0.0, s.0.0) };
    }

    /// The viewport: (0, 0) to (w, h), depth 0 to 1.
    pub fn rs_set_viewport(&self, w: f32, h: f32) {
        let vp = Viewport { x: 0.0, y: 0.0, w, h, min_depth: 0.0, max_depth: 1.0 };
        // SAFETY: ID3D11DeviceContext::RSSetViewports with one viewport.
        unsafe { slot::<unsafe extern "system" fn(Obj, u32, *const Viewport)>(self.0.0, SLOT_ID3D11DeviceContext1_RSSetViewports)(self.0.0, 1, &vp) };
    }

    pub fn rs_set_scissor(&self, r: Rect) {
        // SAFETY: ID3D11DeviceContext::RSSetScissorRects with one rectangle.
        unsafe { slot::<unsafe extern "system" fn(Obj, u32, *const Rect)>(self.0.0, SLOT_ID3D11DeviceContext1_RSSetScissorRects)(self.0.0, 1, &r) };
    }

    /// Copies level 0 of `src` -- all of it, or the box (x, y, w, h) -- to (0, 0) of
    /// `dst`'s level 0. False, and nothing copied, when the box is not inside `src`, does
    /// not fit `dst`, or the two are the same texture.
    pub fn copy_region(&self, dst: &Texture2d, src: &Texture2d, region: Option<(u32, u32, u32, u32)>) -> bool {
        let (sd, dd) = (src.desc(), dst.desc());
        let (x, y, w, h) = region.unwrap_or((0, 0, sd.width, sd.height));
        let inside = |a: u32, n: u32, lim: u32| a.checked_add(n).is_some_and(|e| e <= lim);
        if dst.same(src) || w == 0 || h == 0 || !inside(x, w, sd.width) || !inside(y, h, sd.height) || w > dd.width || h > dd.height {
            return false;
        }
        let b = D3dBox { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
        // SAFETY: ID3D11DeviceContext::CopySubresourceRegion between two live textures,
        // the box inside the source and its size inside the destination (checked above).
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u32, u32, u32, u32, Obj, u32, *const D3dBox)>(self.0.0, SLOT_ID3D11DeviceContext1_CopySubresourceRegion)(self.0.0, dst.0.0, 0, 0, 0, 0, src.0.0, 0, &b) };
        true
    }

    /// Copies the whole of `src` to `dst`, which must be its size and format.
    pub fn copy_resource(&self, dst: &Texture2d, src: &Texture2d) -> bool {
        let (sd, dd) = (src.desc(), dst.desc());
        if dst.same(src) || sd.width != dd.width || sd.height != dd.height || sd.format != dd.format || sd.mip_levels != dd.mip_levels || sd.array_size != dd.array_size || sd.sample_count != dd.sample_count {
            return false;
        }
        // SAFETY: ID3D11DeviceContext::CopyResource between two textures of one shape.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, Obj)>(self.0.0, SLOT_ID3D11DeviceContext1_CopyResource)(self.0.0, dst.0.0, src.0.0) };
        true
    }

    /// Writes w x h pixels (rows `w * bytes-per-pixel` apart) at (x, y) of level 0. False,
    /// and nothing written, when the box is outside the texture or the pixels too few.
    pub fn update_texture(&self, tex: &Texture2d, x: u32, y: u32, w: u32, h: u32, pixels: &[u8]) -> bool {
        let d = tex.desc();
        let Some(bpp) = bytes_per_pixel(d.format) else {
            return false;
        };
        let inside = |a: u32, n: u32, lim: u32| a.checked_add(n).is_some_and(|e| e <= lim);
        if w == 0 || h == 0 || !inside(x, w, d.width) || !inside(y, h, d.height) || pixels.len() < w as usize * h as usize * bpp {
            return false;
        }
        let b = D3dBox { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
        // SAFETY: ID3D11DeviceContext::UpdateSubresource: the box is inside the texture
        // and `pixels` holds every row of it (both checked above).
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u32, *const D3dBox, *const c_void, u32, u32)>(self.0.0, SLOT_ID3D11DeviceContext1_UpdateSubresource)(self.0.0, tex.0.0, 0, &b, pixels.as_ptr().cast(), w * bpp as u32, 0) };
        true
    }

    pub fn clear_render_target_view(&self, rtv: &RenderTargetView, colour: [f32; 4]) {
        // SAFETY: ID3D11DeviceContext::ClearRenderTargetView: the view and four floats.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const f32)>(self.0.0, SLOT_ID3D11DeviceContext1_ClearRenderTargetView)(self.0.0, rtv.0.0, colour.as_ptr()) };
    }

    /// The stencil to 0.
    pub fn clear_stencil(&self, dsv: &DepthStencilView) {
        // SAFETY: ID3D11DeviceContext::ClearDepthStencilView: the view, what to clear,
        // a depth and a stencil value.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u32, f32, u8)>(self.0.0, SLOT_ID3D11DeviceContext1_ClearDepthStencilView)(self.0.0, dsv.0.0, D3D11_CLEAR_STENCIL, 1.0, 0) };
    }

    pub fn generate_mips(&self, srv: &ShaderResourceView) {
        // SAFETY: ID3D11DeviceContext::GenerateMips takes the view.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj)>(self.0.0, SLOT_ID3D11DeviceContext1_GenerateMips)(self.0.0, srv.0.0) };
    }

    /// Whether [`Context::clear_view`] can clear: the context is an ID3D11DeviceContext1
    /// (Windows 8, and Windows 7 with its platform update).
    pub fn can_clear_view(&self) -> bool {
        self.0.query(&IID_ID3D11DeviceContext1).is_ok()
    }

    /// Clears one rectangle of a view (ID3D11DeviceContext1, Windows 8). False where
    /// there is no such interface.
    pub fn clear_view(&self, rtv: &RenderTargetView, colour: [f32; 4], r: Rect) -> bool {
        let Ok(cx1) = self.0.query(&IID_ID3D11DeviceContext1) else {
            return false;
        };
        // SAFETY: ID3D11DeviceContext1::ClearView: the view, four floats, one rectangle.
        unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const f32, *const Rect, u32)>(cx1.0, SLOT_ID3D11DeviceContext1_ClearView)(cx1.0, rtv.0.0, colour.as_ptr(), &r, 1) };
        true
    }
}

impl Factory {
    fn desc(w: u32, h: u32, transparent: bool, flags: u32) -> SwapChainDesc1 {
        SwapChainDesc1 {
            width: w.max(1),
            height: h.max(1),
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            stereo: 0,
            sample_count: 1,
            sample_quality: 0,
            buffer_usage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            buffer_count: 2,
            // a composition swap chain stretches (it has no NONE), at the window's size
            // anyway; what it holds is premultiplied, which is what DWM composes
            scaling: if transparent { DXGI_SCALING_STRETCH } else { DXGI_SCALING_NONE },
            // sequential, not discard: a back buffer keeps what it was last drawn with
            swap_effect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            alpha_mode: if transparent { DXGI_ALPHA_MODE_PREMULTIPLIED } else { DXGI_ALPHA_MODE_IGNORE },
            flags,
        }
    }

    /// A window's swap chain: two BGRA buffers flipping in turn, each keeping its pixels.
    /// `flags`: 0, or DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT for one that
    /// says when the display can take a frame ([`SwapChain::frame_wait`]); the same flags
    /// go to every [`SwapChain::resize_buffers`] of it.
    pub fn create_swap_chain_for_hwnd(&self, dev: &Device, hwnd: Hwnd, w: u32, h: u32, flags: u32) -> Result<SwapChain, Hresult> {
        let d = Factory::desc(w, h, false, flags);
        let mut out = null_mut();
        // SAFETY: IDXGIFactory2::CreateSwapChainForHwnd: the device, a window handle (a
        // bad one is refused), the description, no fullscreen description, no output.
        let hr = unsafe {
            slot::<unsafe extern "system" fn(Obj, Obj, RawHwnd, *const SwapChainDesc1, *const c_void, Obj, *mut Obj) -> Hresult>(self.0.0, SLOT_IDXGIFactory2_CreateSwapChainForHwnd)(
                self.0.0,
                dev.0.0,
                hwnd.0 as RawHwnd,
                &d,
                null(),
                null_mut(),
                &mut out,
            )
        };
        Com::made(hr, out).map(SwapChain)
    }

    /// A swap chain DirectComposition shows with the alpha it has (see [`Composition`]).
    pub fn create_swap_chain_for_composition(&self, dev: &Device, w: u32, h: u32) -> Result<SwapChain, Hresult> {
        let d = Factory::desc(w, h, true, 0);
        let mut out = null_mut();
        // SAFETY: IDXGIFactory2::CreateSwapChainForComposition: the device, the
        // description, no output.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *const SwapChainDesc1, Obj, *mut Obj) -> Hresult>(self.0.0, SLOT_IDXGIFactory2_CreateSwapChainForComposition)(self.0.0, dev.0.0, &d, null_mut(), &mut out) };
        Com::made(hr, out).map(SwapChain)
    }

    /// DXGI is not to take Alt+Enter nor change the window itself.
    pub fn make_window_association(&self, hwnd: Hwnd, flags: u32) {
        // SAFETY: IDXGIFactory::MakeWindowAssociation: a window handle and flags.
        unsafe { slot::<unsafe extern "system" fn(Obj, RawHwnd, u32) -> Hresult>(self.0.0, SLOT_IDXGIFactory2_MakeWindowAssociation)(self.0.0, hwnd.0 as RawHwnd, flags) };
    }
}

impl SwapChain {
    pub fn present(&self, sync_interval: u32) -> Hresult {
        // SAFETY: IDXGISwapChain::Present takes two numbers.
        unsafe { slot::<unsafe extern "system" fn(Obj, u32, u32) -> Hresult>(self.0.0, SLOT_IDXGISwapChain1_Present)(self.0.0, sync_interval, 0) }
    }

    /// Presents saying only `dirty` changed.
    pub fn present_dirty(&self, sync_interval: u32, dirty: Rect) -> Hresult {
        let pp = PresentParameters { dirty_rects_count: 1, dirty_rects: &dirty, scroll_rect: null(), scroll_offset: null() };
        // SAFETY: IDXGISwapChain1::Present1: the parameters point at one rectangle that
        // outlives the call.
        unsafe { slot::<unsafe extern "system" fn(Obj, u32, u32, *const PresentParameters) -> Hresult>(self.0.0, SLOT_IDXGISwapChain1_Present1)(self.0.0, sync_interval, 0, &pp) }
    }

    /// The buffer drawn next.
    pub fn back_buffer(&self) -> Result<Texture2d, Hresult> {
        let mut out = null_mut();
        // SAFETY: IDXGISwapChain::GetBuffer(0) as an ID3D11Texture2D.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *const Guid, *mut Obj) -> Hresult>(self.0.0, SLOT_IDXGISwapChain1_GetBuffer)(self.0.0, 0, &IID_ID3D11Texture2D, &mut out) };
        Com::made(hr, out).map(Texture2d)
    }

    /// The same buffers at a new size. Every view of the old ones must be gone first.
    /// `flags`: the ones the swap chain was made with.
    pub fn resize_buffers(&self, w: u32, h: u32, flags: u32) -> Hresult {
        // SAFETY: IDXGISwapChain::ResizeBuffers: the count and format kept (0, UNKNOWN).
        unsafe { slot::<unsafe extern "system" fn(Obj, u32, u32, u32, u32, u32) -> Hresult>(self.0.0, SLOT_IDXGISwapChain1_ResizeBuffers)(self.0.0, 0, w, h, DXGI_FORMAT_UNKNOWN, flags) }
    }

    /// For a swap chain made with DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT:
    /// `latency` frames in flight at most, and the handle that is signalled when the
    /// display can take another (IDXGISwapChain2, Windows 8.1). None where there is no such
    /// interface.
    pub fn frame_wait(&self, latency: u32) -> Option<FrameWait> {
        let s2 = self.0.query(&IID_IDXGISwapChain2).ok()?;
        // SAFETY: IDXGISwapChain2::SetMaximumFrameLatency takes a count.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(s2.0, SLOT_IDXGISwapChain2_SetMaximumFrameLatency)(s2.0, latency.max(1)) };
        if hr < 0 {
            return None;
        }
        // SAFETY: IDXGISwapChain2::GetFrameLatencyWaitableObject answers a handle (null when
        // it has none) that is the caller's to close.
        let h = unsafe { slot::<unsafe extern "system" fn(Obj) -> *mut c_void>(s2.0, SLOT_IDXGISwapChain2_GetFrameLatencyWaitableObject)(s2.0) };
        (!h.is_null()).then(|| FrameWait(h))
    }
}

/// What says when the display can take a frame of a swap chain ([`SwapChain::frame_wait`]):
/// a handle to wait on, closed when this goes.
pub struct FrameWait(*mut c_void);

impl FrameWait {
    /// The handle's value, for a wait that takes one (`win::wait_messages_first`).
    pub fn raw(&self) -> isize {
        self.0 as isize
    }

    /// Takes one "the display can take a frame" off the handle if there is one now,
    /// without waiting. True when one was taken.
    pub fn take_now(&self) -> bool {
        // SAFETY: the live handle, a wait of no time.
        unsafe { WaitForSingleObject(self.0, 0) == 0 }
    }
}

impl Drop for FrameWait {
    fn drop(&mut self) {
        // SAFETY: the handle GetFrameLatencyWaitableObject gave, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The DirectComposition device the see-through windows' trees are made on: one for all
/// of them (one each made every popup pay for a device as it opened).
pub struct CompositionDevice(Com);

/// A see-through window's DirectComposition tree: the window's target and one visual
/// showing a swap chain. Kept for as long as the window shows it.
pub struct Composition {
    _visual: Com,
    _target: Com,
}

impl CompositionDevice {
    pub fn new(dev: &Device) -> Result<CompositionDevice, Hresult> {
        let dxgi = dev.0.query(&IID_IDXGIDevice)?;
        let mut out = null_mut();
        // SAFETY: DCompositionCreateDevice over the device's IDXGIDevice.
        let hr = unsafe { DCompositionCreateDevice(dxgi.0, &IID_IDCompositionDevice, &mut out) };
        Com::made(hr, out).map(CompositionDevice)
    }

    /// Puts `swap` (made by `create_swap_chain_for_composition`) on `hwnd`.
    pub fn show(&self, hwnd: Hwnd, swap: &SwapChain) -> Result<Composition, Hresult> {
        let comp = &self.0;
        let mut out = null_mut();
        // SAFETY: IDCompositionDevice::CreateTargetForHwnd: a window handle (a bad one is
        // refused), topmost.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, RawHwnd, i32, *mut Obj) -> Hresult>(comp.0, SLOT_IDCompositionDevice_CreateTargetForHwnd)(comp.0, hwnd.0 as RawHwnd, 1, &mut out) };
        let target = Com::made(hr, out)?;
        let mut out = null_mut();
        // SAFETY: IDCompositionDevice::CreateVisual writes one visual.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj) -> Hresult>(comp.0, SLOT_IDCompositionDevice_CreateVisual)(comp.0, &mut out) };
        let visual = Com::made(hr, out)?;
        // SAFETY: IDCompositionVisual::SetContent takes an IUnknown: the swap chain.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj) -> Hresult>(visual.0, SLOT_IDCompositionVisual_SetContent)(visual.0, swap.0.0) };
        if hr < 0 {
            return Err(hr);
        }
        // SAFETY: IDCompositionTarget::SetRoot takes the visual.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj) -> Hresult>(target.0, SLOT_IDCompositionTarget_SetRoot)(target.0, visual.0) };
        if hr < 0 {
            return Err(hr);
        }
        // SAFETY: IDCompositionDevice::Commit takes nothing.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(comp.0, SLOT_IDCompositionDevice_Commit)(comp.0) };
        if hr < 0 {
            return Err(hr);
        }
        Ok(Composition { _visual: visual, _target: target })
    }
}
