//! The graphics backend on Direct3D 11 (DIL's dil_d3d11.cpp and dil_d3d11.h): the device,
//! textures, the frame, and what makes a window drawable -- a flip-model swap chain per
//! window, and getting the frame out again.
//!
//! The twin of `gl.rs`: the same passes, effects and layer cache, with Direct3D's state
//! objects where GL has calls. What differs is Direct3D's own: rows run top down
//! everywhere (nothing is flipped, `screen_rows_up` is false), a one-channel texture is
//! told apart by a flag in the constant buffer, and the shaders are bytecode
//! (`rdil_shaders::d3d11`, DECISIONS.md D21).
//!
//! Video is decoded on a device beside this one (rdil-video), which hands its pictures over
//! through draw_into().
use super::{Format, FrameStats};
use crate::draw::{
    BLUR_REACH, BackdropRegion, BlendFactor, BlendMode, CachedLayerSlot, ClipRect, CustomEffect, DrawCmd, DrawList, DrawVert, EffectKind, EffectParams, HeldTarget, LayerPlan, Sampler, StencilMode, TextureId, VARIANT_COUNT, Variant, VariantParams, Vec2,
    backdrop_params, backdrop_region, blend_needs_shader, draw_shared, effect_mesh, f2i, give_layer_plan, match_layers_in, note_texture, porter_duff, run_before_render, scale_columns_dp, set_draw_shared, take_layer_plan, variant_shader,
};

use rdil_core::pod::bytes_of;
use rdil_shaders::d3d11 as code;
pub use rdil_sys::d3d11::Hwnd;
use rdil_sys::d3d11::{
    self as d3d, BlendDesc, Buffer, Composition, Context, DepthStencilDesc, DepthStencilState, DepthStencilView, Device, Factory, Hresult, InputElement, PixelShader, Rect, RenderTargetView, ShaderResourceView, StencilOpDesc, SwapChain, Texture2d,
    Texture2dDesc, VertexShader,
};
use std::cell::RefCell;

fn complain(what: &str, hr: Hresult) {
    rdil_core::log::error("rdil", &format!("Direct3D 11: {what} failed (0x{:08x})", hr as u32));
}

/// The constant buffer, mirrored from rdil_d3d11.hlsl's `Frame`: proj, flags, effect,
/// color and offset (four floats each), then a ShaderEffect's sixteen numbers and a
/// shader variant's uP0..uP3.
const CONSTS_FLOATS: usize = 52;

#[derive(Default)]
struct Texture {
    tex: Option<Texture2d>,
    srv: Option<ShaderResourceView>,
    fmt: Option<Format>,
    w: i32,
    h: i32,
    /// asked for while the device was made on its thread (start_device): its pixels kept
    /// here, the texture made from them once the device is there
    waiting: Option<Vec<u8>>,
}

struct Target {
    tex: Texture2d,
    rtv: RenderTargetView,
    srv: ShaderResourceView,
    /// a stencil, made the first time a pass drawn into it asks for one (stencil-then-cover
    /// fills), and kept with it
    dsv: Option<DepthStencilView>,
    w: i32,
    h: i32,
    /// a full mip chain (layer.mipmap)
    mips: bool,
    busy: bool,
    held: bool,
    idle: i32,
}

impl HeldTarget for Target {
    fn set_held(&mut self, held: bool) {
        self.held = held;
    }
}

#[derive(Clone)]
struct CustomShader {
    glsl: String,
    code: &'static [u8],
    ps: Option<PixelShader>,
    /// the same text as a vertex stage
    vs: Option<VertexShader>,
}

/// The backdrop copy a blend mode reads: one per format a target has -- the swap chain's,
/// the layers', render_to_rgba()'s -- grown and kept.
#[derive(Default)]
struct Backdrop {
    tex: Option<Texture2d>,
    srv: Option<ShaderResourceView>,
    w: i32,
    h: i32,
    fmt: u32,
}

/// What make_state() makes: everything ordinary drawing needs.
struct State {
    vs: VertexShader,
    layout: d3d::InputLayout,
    ps_main: PixelShader,
    cb: Buffer,
    blend_on: d3d::BlendState,
    blend_off: d3d::BlendState,
    raster: d3d::RasterizerState,
    depth_off: DepthStencilState,
    /// Linear: level 0 only, as GL's textures filter
    sampler: d3d::SamplerState,
    /// something to sample when a command has no texture
    white: ShaderResourceView,
}

#[derive(Default)]
struct Backend {
    dev: Option<Device>,
    ctx: Option<Context>,
    factory: Option<Factory>,
    warp: bool,
    /// the see-through windows' composition device: one for all of them, made with the
    /// first (one each made every popup pay for a device as it opened)
    comp: Option<d3d::CompositionDevice>,
    state: Option<State>,
    /// blur, shadow: made when first asked
    ps_blur: Option<PixelShader>,
    ps_shadow: Option<PixelShader>,
    /// a ShaderEffect vertex stage's dil_Matrix, made when first asked
    cb_vs: Option<Buffer>,
    /// ...and the grid it runs over
    mesh_vbo: Option<Buffer>,
    vbo: Option<Buffer>,
    ibo: Option<Buffer>,
    fx_vbo: Option<Buffer>,
    /// by BlendMode, made when first asked
    blend_modes: Vec<Option<d3d::BlendState>>,
    /// stencil-then-cover fills, by StencilMode, and a blend state that writes no colour
    /// for the counting: made when first asked
    stencil_states: [Option<DepthStencilState>; 6],
    blend_no_colour: Option<d3d::BlendState>,
    /// ClearType glyphs (Variant::LcdText), made when first asked
    blend_lcd: Option<d3d::BlendState>,
    /// Sampler::Nearest, and Sampler::Mipmap (trilinear): made when first asked
    sampler_point: Option<d3d::SamplerState>,
    sampler_mip: Option<d3d::SamplerState>,
    /// TextureId - 1
    textures: Vec<Texture>,
    free_ids: Vec<u32>,
    targets: Vec<Target>,
    cache: Vec<CachedLayerSlot>,
    custom: Vec<CustomShader>,
    backdrop: [Backdrop; 3],
    /// the shader variants, made the first time a command asks
    variants: Vec<Option<PixelShader>>,
    variant_tried: [bool; VARIANT_COUNT],
    /// where render() draws its pass 0, and how big that is
    screen_rtv: Option<RenderTargetView>,
    screen_w: i32,
    screen_h: i32,
    generation: i32,
    ready: bool,
    lost: bool,
    stats: FrameStats,
}

impl Backend {
    fn new(generation: i32) -> Backend {
        Backend { generation, ..Backend::default() }
    }
}

/// What a device is, for a host to show: "Direct3D 11 (NVIDIA GeForce RTX ...)",
/// "Direct3D 11 (WARP)".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    pub text: String,
    pub warp: bool,
}

/// One window's swap chain and what goes with it.
struct WindowTarget {
    hwnd: Hwnd,
    swap: Option<SwapChain>,
    rtv: Option<RenderTargetView>,
    w: i32,
    h: i32,
    vsync: bool,
    /// a see-through window's: its swap chain is a visual DWM composes with the alpha it
    /// has, not the window's own surface
    transparent: bool,
    comp: Option<Composition>,
    /// frames presented since the buffers were made: with two buffers flipping in turn,
    /// the one drawn next was presented two frames ago once both have been
    presented: i32,
    /// what the swap chain was made with, which every ResizeBuffers repeats
    swap_flags: u32,
    /// The main window's: a swap chain that says when the display can take a frame. The
    /// host waits on it with its messages instead of inside Present, so a frame is built
    /// as late as it can be and the pump stays awake.
    frame_wait: Option<d3d::FrameWait>,
    /// A wait came through and took the one frame the chain allows; a Present gives it
    /// back. Nobody waits again before (the wait would never end).
    frame_token: bool,
    /// the last present came straight back with nothing shown (present_sync())
    occluded: bool,
    /// how many frames the chain was told it may have in flight (make_swap)
    frame_latency: u32,
}

impl WindowTarget {
    fn release_swap(&mut self) {
        self.frame_wait = None;
        self.frame_token = false;
        self.swap = None;
    }
}

/// A window the backend draws into: what create_main() and create_secondary() give.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowId(u32);

#[derive(Default)]
struct Windows {
    /// WindowId - 1; None once destroyed
    slots: Vec<Option<WindowTarget>>,
    force_warp: bool,
    info: DeviceInfo,
    /// between begin() and present(): the frame holds the swap chain's target view, and
    /// a resize arrives synchronously in the middle of it
    in_frame: bool,
    /// In software since a recovery found no hardware device (a driver being updated has
    /// no adapter for a few seconds): how many more times begin() looks for the hardware
    /// again, and when next. Nothing looked before, and the app drew in software until it
    /// was closed.
    hw_probes_left: i32,
    hw_probe_at: Option<std::time::Instant>,
}

const HW_PROBES: i32 = 12;
const HW_PROBE_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

thread_local! {
    static BE: RefCell<Backend> = RefCell::new(Backend::new(1));
    static WINDOWS: RefCell<Windows> = RefCell::new(Windows::default());
    /// A ShaderEffect's bytecode, registered by generated code: outside the Backend that
    /// lost() resets.
    static REGISTRY: RefCell<Vec<(String, &'static [u8])>> = const { RefCell::new(Vec::new()) };
}

// ---- the device made on a thread (DIL's start_device) ----

/// The device made on a thread from the app's start, while the window, the fonts and the
/// first frame are: making it took 55-65 ms of a ~120 ms launch (DIL, an app 2026-11-22).
/// Whatever asks for the backend before that thread is done waits for it (non-lazy), or
/// the frame is not drawn until it is (lazy: an app with no OpenGL fallback).
struct Early {
    started: bool,
    lazy: bool,
    force_warp: bool,
    thread: Option<std::thread::JoinHandle<()>>,
    result: Option<Result<(d3d::Handover, bool), d3d::Hresult>>,
    made_ms: f64,
    waited_ms: f64,
}

static EARLY: std::sync::Mutex<Early> = std::sync::Mutex::new(Early { started: false, lazy: false, force_warp: false, thread: None, result: None, made_ms: 0.0, waited_ms: 0.0 });
/// Set by the thread once the device is made, before it wakes the host: from then on
/// device_pending() answers false although the thread has not ended yet.
static EARLY_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn early() -> std::sync::MutexGuard<'static, Early> {
    EARLY.lock().unwrap_or_else(|p| p.into_inner())
}

/// D3D11CreateDevice as make_device() calls it, on whatever thread: hardware (11.1, then
/// 11.0 down), WARP when that fails or is asked for. (made, warp)
fn create_any(force_warp: bool) -> Result<(d3d::MadeDevice, bool), d3d::Hresult> {
    const LEVELS: [u32; 4] = [d3d::D3D_FEATURE_LEVEL_11_1, d3d::D3D_FEATURE_LEVEL_11_0, d3d::D3D_FEATURE_LEVEL_10_1, d3d::D3D_FEATURE_LEVEL_10_0];
    let flags = d3d::D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    let mut made = Err(d3d::E_FAIL);
    if !force_warp {
        made = Device::create(d3d::D3D_DRIVER_TYPE_HARDWARE, flags, &LEVELS);
        if matches!(made, Err(d3d::E_INVALIDARG)) {
            // no 11.1 runtime: try without it
            made = Device::create(d3d::D3D_DRIVER_TYPE_HARDWARE, flags, &LEVELS[1..]);
        }
    }
    if made.is_ok() {
        return made.map(|m| (m, false));
    }
    // RDP, a VM, the basic display adapter: the software rasteriser, so the app always runs
    Device::create(d3d::D3D_DRIVER_TYPE_WARP, flags, &LEVELS[1..]).map(|m| (m, true))
}

/// Starts making the device on a thread. `lazy`: the main window's swap chain is made at
/// its first frame, which is not drawn until the device is there (an app with Direct3D 11
/// alone); otherwise create_main() waits for the thread. `ready` is called by that thread
/// as it ends (the host's wake).
pub fn start_device(force_warp: bool, lazy: bool, ready: fn()) {
    let already = BE.with(|b| b.borrow().dev.is_some());
    let mut e = early();
    if e.started || already {
        return;
    }
    e.started = true;
    e.lazy = lazy;
    e.force_warp = force_warp;
    EARLY_DONE.store(false, std::sync::atomic::Ordering::Release);
    let t0 = std::time::Instant::now();
    let spawned = std::thread::Builder::new().name("rdil-d3d11-device".into()).spawn(move || {
        let made = create_any(force_warp).map(|(m, warp)| (d3d::Handover::new(m), warp));
        {
            let mut e = early();
            e.result = Some(made);
            e.made_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        EARLY_DONE.store(true, std::sync::atomic::Ordering::Release);
        ready();
    });
    match spawned {
        Ok(h) => e.thread = Some(h),
        Err(_) => e.started = false, // made where it is asked for, then
    }
}

/// The device is still being made on its thread.
pub fn device_pending() -> bool {
    let e = early();
    e.started && e.thread.is_some() && !EARLY_DONE.load(std::sync::atomic::Ordering::Acquire)
}

/// What the thread did, for the start trace ("" when none ran).
pub fn start_note() -> String {
    let e = early();
    if !e.started {
        return String::new();
    }
    {
        use rdil_core::text::fixed;
        format!("device made on a thread in {} ms; the window's thread waited {} ms for it", fixed(e.made_ms, 1), fixed(e.waited_ms, 1))
    }
}

/// A device made on the thread that nobody has taken yet (DIL's g_early_pending): the
/// thread running or done. Not device_pending(), which turns false as the thread ends --
/// a texture asked for between then and the first begin() would find no device to make
/// it on and get id 0 (an app's text late and its icons blank, 2026-12-13).
fn early_untaken() -> bool {
    let e = early();
    e.started && (e.thread.is_some() || e.result.is_some())
}

/// The thread's device into the backend, waiting for it to end. False when no thread
/// ran (or what it made is taken already).
fn take_early(b: &mut Backend) -> Option<DeviceInfo> {
    let (thread, t0) = {
        let mut e = early();
        if !e.started {
            return None;
        }
        (e.thread.take(), std::time::Instant::now())
    };
    let thread = thread?;
    let _ = thread.join();
    let mut e = early();
    e.waited_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let result = e.result.take()?;
    drop(e);
    let (made, warp) = match result {
        Ok((h, warp)) => (h.take(), warp),
        Err(hr) => {
            complain("D3D11CreateDevice", hr);
            return None;
        }
    };
    Some(install_device(b, made, warp))
}

fn install_device(b: &mut Backend, made: d3d::MadeDevice, warp: bool) -> DeviceInfo {
    b.warp = warp;
    b.factory = made.device.factory().ok();
    let mut info = DeviceInfo { text: String::new(), warp };
    if b.factory.is_some()
        && let Some(name) = made.device.adapter_name()
    {
        info.text = format!("Direct3D 11 ({name}{})", if warp { ", WARP" } else { "" });
    }
    if info.text.is_empty() {
        info.text = format!("Direct3D 11{}", if warp { " (WARP)" } else { "" });
    }
    b.dev = Some(made.device);
    b.ctx = Some(made.context);
    info
}

/// The textures asked for while the device was made: made now, from their pixels.
fn make_waiting(b: &mut Backend) {
    let Some(dev) = b.dev.clone() else { return };
    for t in &mut b.textures {
        let Some(px) = t.waiting.take() else { continue };
        let Some(fmt) = t.fmt else { continue };
        let d = Texture2dDesc::new(t.w as u32, t.h as u32, dxgi_format(fmt), d3d::D3D11_BIND_SHADER_RESOURCE);
        match dev.create_texture2d(&d, Some((&px, t.w as u32 * fmt.bytes() as u32))).and_then(|tex| Ok((dev.create_shader_resource_view(&tex)?, tex))) {
            Ok((srv, tex)) => {
                t.tex = Some(tex);
                t.srv = Some(srv);
            }
            Err(hr) => complain("CreateTexture2D", hr),
        }
    }
}

/// The thread's device taken, the backend made ready and what waited made, when the
/// thread is done: what a lazy main window's first begin() does.
fn ready_early(b: &mut Backend) -> bool {
    if b.dev.is_some() {
        return true;
    }
    if !EARLY_DONE.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    let Some(info) = take_early(b) else { return false };
    WINDOWS.with(|ws| ws.borrow_mut().info = info);
    if !init_be(b) {
        return false;
    }
    make_waiting(b);
    true
}

// ---- device ----
fn make_device(b: &mut Backend, force_warp: bool) -> Option<DeviceInfo> {
    // made on a thread already (start_device): that one, when it was made the same way
    let same = {
        let e = early();
        e.started && e.force_warp == force_warp && (e.thread.is_some() || e.result.is_some())
    };
    if same && let Some(info) = take_early(b) {
        return b.factory.is_some().then_some(info);
    }
    const LEVELS: [u32; 4] = [d3d::D3D_FEATURE_LEVEL_11_1, d3d::D3D_FEATURE_LEVEL_11_0, d3d::D3D_FEATURE_LEVEL_10_1, d3d::D3D_FEATURE_LEVEL_10_0];
    let flags = d3d::D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    let mut made = Err(d3d::E_FAIL);
    b.warp = false;
    if !force_warp {
        made = Device::create(d3d::D3D_DRIVER_TYPE_HARDWARE, flags, &LEVELS);
        if matches!(made, Err(d3d::E_INVALIDARG)) {
            // no 11.1 runtime: try without it
            made = Device::create(d3d::D3D_DRIVER_TYPE_HARDWARE, flags, &LEVELS[1..]);
        }
    }
    if made.is_err() {
        // RDP, a VM, the basic display adapter: the software rasteriser, so the app
        // always runs
        b.warp = true;
        made = Device::create(d3d::D3D_DRIVER_TYPE_WARP, flags, &LEVELS[1..]);
    }
    let made = match made {
        Ok(m) => m,
        Err(hr) => {
            complain("D3D11CreateDevice", hr);
            return None;
        }
    };
    b.factory = made.device.factory().ok();
    let mut info = DeviceInfo { text: String::new(), warp: b.warp };
    if b.factory.is_some()
        && let Some(name) = made.device.adapter_name()
    {
        info.text = format!("Direct3D 11 ({name}{})", if b.warp { ", WARP" } else { "" });
    }
    if info.text.is_empty() {
        info.text = format!("Direct3D 11{}", if b.warp { " (WARP)" } else { "" });
    }
    b.dev = Some(made.device);
    b.ctx = Some(made.context);
    b.factory.is_some().then_some(info)
}

fn make_ps(dev: &Device, code: &[u8]) -> Option<PixelShader> {
    match dev.create_pixel_shader(code) {
        Ok(ps) => Some(ps),
        Err(hr) => {
            complain("CreatePixelShader", hr);
            None
        }
    }
}

fn effect_ps(b: &mut Backend, k: EffectKind) -> Option<PixelShader> {
    let dev = b.dev.clone()?;
    let (slot, bytes) = match k {
        EffectKind::Blur => (&mut b.ps_blur, code::PS_BLUR),
        EffectKind::Shadow => (&mut b.ps_shadow, code::PS_SHADOW),
        _ => return None,
    };
    if slot.is_none() {
        *slot = make_ps(&dev, bytes);
    }
    slot.clone()
}

fn registered(glsl: &str) -> Option<&'static [u8]> {
    REGISTRY.with(|r| r.borrow().iter().find(|e| e.0 == glsl).map(|e| e.1))
}

fn custom_ps(b: &mut Backend, glsl: Option<&str>) -> Option<PixelShader> {
    let glsl = glsl.filter(|s| !s.is_empty())?;
    if let Some(c) = b.custom.iter().find(|c| c.glsl == glsl) {
        return c.ps.clone();
    }
    let mut c = CustomShader { glsl: glsl.to_string(), code: registered(glsl).unwrap_or(&[]), ps: None, vs: None };
    if c.code.is_empty() {
        rdil_core::log::error("rdil", "a ShaderEffect has no Direct3D 11 shader: it was not translated (register_shader)");
    } else {
        c.ps = b.dev.as_ref().and_then(|dev| make_ps(dev, c.code));
    }
    b.custom.push(c);
    b.custom.last().and_then(|c| c.ps.clone())
}

/// A shader variant's pixel shader, or None: nothing registered one (the command is drawn
/// with the main shader) or it would not load.
fn variant_ps(b: &mut Backend, v: Variant) -> Option<PixelShader> {
    let i = v as usize;
    if i == 0 || i >= VARIANT_COUNT {
        return None;
    }
    if b.variants.len() < VARIANT_COUNT {
        b.variants.resize(VARIANT_COUNT, None);
    }
    if b.variants[i].is_some() || b.variant_tried[i] {
        return b.variants[i].clone();
    }
    let bytes = variant_shader(v)?.d3d11?;
    b.variant_tried[i] = true;
    b.variants[i] = b.dev.as_ref().and_then(|dev| make_ps(dev, bytes));
    b.variants[i].clone()
}

/// A ShaderEffect's vertex stage: vs_4_0 bytecode, registered under its text like a pixel
/// shader's.
fn custom_vs(b: &mut Backend, glsl: Option<&str>) -> Option<VertexShader> {
    let glsl = glsl.filter(|s| !s.is_empty())?;
    if let Some(c) = b.custom.iter().find(|c| c.glsl == glsl && c.vs.is_some()) {
        return c.vs.clone();
    }
    if let Some(bytes) = registered(glsl) {
        return match b.dev.as_ref()?.create_vertex_shader(bytes) {
            Ok(vs) => {
                b.custom.push(CustomShader { glsl: glsl.to_string(), code: bytes, ps: None, vs: Some(vs.clone()) });
                Some(vs)
            }
            Err(hr) => {
                complain("CreateVertexShader", hr);
                None
            }
        };
    }
    rdil_core::log::error("rdil", "a ShaderEffect's vertex stage has no Direct3D 11 shader: it was not translated (register_shader)");
    None
}

// ---- layer targets ----
fn take_target(b: &mut Backend, mut w: i32, mut h: i32, mips: bool) -> i32 {
    if w <= 0 || h <= 0 {
        return -1;
    }
    w = w.min(4096);
    h = h.min(4096);
    for (i, t) in b.targets.iter_mut().enumerate() {
        if !t.busy && !t.held && t.w == w && t.h == h && t.mips == mips {
            t.busy = true;
            t.idle = 0;
            return i as i32;
        }
    }
    let Some(dev) = b.dev.as_ref() else { return -1 };
    let mut d = Texture2dDesc::new(w as u32, h as u32, d3d::DXGI_FORMAT_R8G8B8A8_UNORM, d3d::D3D11_BIND_RENDER_TARGET | d3d::D3D11_BIND_SHADER_RESOURCE);
    d.mip_levels = if mips { 0 } else { 1 }; // 0: the whole chain
    d.misc_flags = if mips { d3d::D3D11_RESOURCE_MISC_GENERATE_MIPS } else { 0 };
    let made = dev.create_texture2d(&d, None).and_then(|tex| {
        let rtv = dev.create_render_target_view(&tex)?;
        let srv = dev.create_shader_resource_view(&tex)?;
        Ok((tex, rtv, srv))
    });
    match made {
        Ok((tex, rtv, srv)) => {
            b.targets.push(Target { tex, rtv, srv, dsv: None, w, h, mips, busy: true, held: false, idle: 0 });
            b.targets.len() as i32 - 1
        }
        Err(hr) => {
            complain("layer texture", hr);
            -1
        }
    }
}

/// Target `t`'s stencil, made the first time a pass needs one. False when it cannot be
/// had; the pass's stencil commands are then not drawn.
fn attach_stencil(dev: &Device, t: &mut Target) -> bool {
    if t.dsv.is_some() {
        return true;
    }
    let d = Texture2dDesc::new(t.w as u32, t.h as u32, d3d::DXGI_FORMAT_D24_UNORM_S8_UINT, d3d::D3D11_BIND_DEPTH_STENCIL);
    match dev.create_texture2d(&d, None).and_then(|ds| dev.create_depth_stencil_view(&ds)) {
        Ok(dsv) => {
            t.dsv = Some(dsv);
            true
        }
        Err(hr) => {
            complain("layer stencil", hr);
            false
        }
    }
}

/// What a command does with the stencil: see gl.rs's set_stencil(). None for
/// StencilMode::None, or when it cannot be made.
fn stencil_state(b: &mut Backend, m: StencilMode) -> Option<DepthStencilState> {
    let i = m as usize;
    if m == StencilMode::None || i >= 6 {
        return None;
    }
    if b.stencil_states[i].is_some() {
        return b.stencil_states[i].clone();
    }
    let op = StencilOpDesc { fail_op: d3d::D3D11_STENCIL_OP_KEEP, depth_fail_op: d3d::D3D11_STENCIL_OP_KEEP, pass_op: d3d::D3D11_STENCIL_OP_KEEP, func: d3d::D3D11_COMPARISON_ALWAYS };
    let mut d = DepthStencilDesc { depth_enable: 0, depth_write_mask: 0, depth_func: 0, stencil_enable: 1, stencil_read_mask: 0xFF, stencil_write_mask: 0xFF, front: op, back: op };
    match m {
        StencilMode::FillNonZero => {
            // a layer is drawn upside down, which turns every triangle over and leaves
            // the count's being 0 or not as it was
            d.front.pass_op = d3d::D3D11_STENCIL_OP_INCR;
            d.back.pass_op = d3d::D3D11_STENCIL_OP_DECR;
        }
        StencilMode::FillEvenOdd => {
            d.stencil_write_mask = 0x01;
            d.front.pass_op = d3d::D3D11_STENCIL_OP_INVERT;
            d.back.pass_op = d3d::D3D11_STENCIL_OP_INVERT;
        }
        StencilMode::Fringe => {
            d.stencil_write_mask = 0x00;
            d.front.func = d3d::D3D11_COMPARISON_EQUAL;
            d.back.func = d3d::D3D11_COMPARISON_EQUAL;
        }
        StencilMode::CoverNonZero | StencilMode::CoverEvenOdd => {
            d.stencil_read_mask = if m == StencilMode::CoverNonZero { 0xFF } else { 0x01 };
            for f in [&mut d.front, &mut d.back] {
                f.func = d3d::D3D11_COMPARISON_NOT_EQUAL;
                f.pass_op = d3d::D3D11_STENCIL_OP_ZERO;
                f.fail_op = d3d::D3D11_STENCIL_OP_ZERO;
            }
        }
        StencilMode::None => {}
    }
    b.stencil_states[i] = b.dev.as_ref()?.create_depth_stencil_state(&d).ok();
    b.stencil_states[i].clone()
}

/// The premultiplied blend every state starts from: ONE, INV_SRC_ALPHA for both.
fn blend_desc(enable: bool) -> BlendDesc {
    BlendDesc {
        enable: enable as i32,
        src: d3d::D3D11_BLEND_ONE,
        dest: d3d::D3D11_BLEND_INV_SRC_ALPHA,
        op: d3d::D3D11_BLEND_OP_ADD,
        src_alpha: d3d::D3D11_BLEND_ONE,
        dest_alpha: d3d::D3D11_BLEND_INV_SRC_ALPHA,
        op_alpha: d3d::D3D11_BLEND_OP_ADD,
        write_mask: d3d::D3D11_COLOR_WRITE_ENABLE_ALL as u8,
    }
}

fn blend_no_colour(b: &mut Backend) -> Option<d3d::BlendState> {
    if b.blend_no_colour.is_none() {
        let mut bd = blend_desc(false);
        bd.dest = d3d::D3D11_BLEND_ZERO;
        bd.dest_alpha = d3d::D3D11_BLEND_ZERO;
        bd.write_mask = 0;
        b.blend_no_colour = b.dev.as_ref()?.create_blend_state(&bd).ok();
    }
    b.blend_no_colour.clone()
}

/// Variant::LcdText's dual-source blend: each colour channel hidden by its own subpixel's
/// coverage (the shader's second output), alpha as ever.
fn blend_lcd(b: &mut Backend) -> Option<d3d::BlendState> {
    if b.blend_lcd.is_none() {
        let mut bd = blend_desc(true);
        bd.dest = d3d::D3D11_BLEND_INV_SRC1_COLOR;
        b.blend_lcd = b.dev.as_ref()?.create_blend_state(&bd).ok();
    }
    b.blend_lcd.clone()
}

fn trim_targets(b: &mut Backend) {
    let mut remap = vec![-1i32; b.targets.len()];
    let mut kept = Vec::with_capacity(b.targets.len());
    for (i, mut t) in std::mem::take(&mut b.targets).into_iter().enumerate() {
        if t.held || t.busy {
            t.idle = 0;
        } else {
            t.idle += 1;
        }
        if t.idle <= 60 {
            remap[i] = kept.len() as i32;
            kept.push(t);
        }
    }
    b.targets = kept;
    for c in &mut b.cache {
        c.target = if c.target >= 0 { remap[c.target as usize] } else { -1 };
    }
}

// ---- buffers and state ----
/// `buf` made at least `need` bytes: 64 KiB to start with, doubled until it fits.
fn ensure_buffer(dev: &Device, buf: &mut Option<Buffer>, need: usize, bind: u32) -> bool {
    let have = buf.as_ref().map_or(0, |b| b.size());
    if buf.is_some() && have >= need {
        return true;
    }
    let mut size = if have != 0 { have } else { 64 * 1024 };
    while size < need {
        size *= 2;
    }
    *buf = None;
    match dev.create_dynamic_buffer(size as u32, bind) {
        Ok(made) => {
            *buf = Some(made);
            true
        }
        Err(hr) => {
            complain("CreateBuffer", hr);
            false
        }
    }
}

fn make_state(b: &mut Backend) -> bool {
    let Some(dev) = b.dev.clone() else {
        return false;
    };
    let step = |what: &'static str| move |hr: Hresult| complain(what, hr);
    let made = (|| -> Result<State, ()> {
        let vs = dev.create_vertex_shader(code::VS_MAIN).map_err(step("CreateVertexShader"))?;
        let ps_main = make_ps(&dev, code::PS_MAIN).ok_or(())?;
        // (the layout is written for a 20-byte DrawVert: draw/mod.rs asserts it)
        let el = [
            InputElement { semantic: c"POSITION", format: d3d::DXGI_FORMAT_R32G32_FLOAT, offset: 0 },
            InputElement { semantic: c"TEXCOORD", format: d3d::DXGI_FORMAT_R32G32_FLOAT, offset: 8 },
            InputElement { semantic: c"COLOR", format: d3d::DXGI_FORMAT_R8G8B8A8_UNORM, offset: 16 },
        ];
        let layout = dev.create_input_layout(&el, code::VS_MAIN).map_err(step("CreateInputLayout"))?;
        let cb = dev.create_dynamic_buffer((CONSTS_FLOATS * 4) as u32, d3d::D3D11_BIND_CONSTANT_BUFFER).map_err(step("constant buffer"))?;
        let blend_on = dev.create_blend_state(&blend_desc(true)).map_err(step("blend state"))?;
        let blend_off = dev.create_blend_state(&blend_desc(false)).map_err(step("blend state"))?;
        let raster = dev.create_rasterizer_state(true).map_err(step("rasterizer state"))?;
        let depth_off = dev.create_depth_stencil_state(&DepthStencilDesc::default()).map_err(step("depth state"))?;
        // level 0 only: a texture another Image had mipmapped is filtered through its
        // mips only by a command that asks for Mipmap
        let sampler = dev.create_sampler_state(d3d::D3D11_FILTER_MIN_MAG_MIP_LINEAR, 0.0).map_err(step("sampler"))?;
        // something to sample when a command has no texture
        let mut td = Texture2dDesc::new(1, 1, d3d::DXGI_FORMAT_R8G8B8A8_UNORM, d3d::D3D11_BIND_SHADER_RESOURCE);
        td.usage = d3d::D3D11_USAGE_IMMUTABLE;
        let white = dev.create_texture2d(&td, Some((&[0xFF; 4], 4))).and_then(|t| dev.create_shader_resource_view(&t)).map_err(step("white texture"))?;
        Ok(State { vs, layout, ps_main, cb, blend_on, blend_off, raster, depth_off, sampler, white })
    })();
    b.state = made.ok();
    b.state.is_some()
}

// ---- the interface gpu/mod.rs forwards to ----
pub fn generation() -> i32 {
    BE.with(|b| b.borrow().generation)
}

pub fn ready() -> bool {
    BE.with(|b| {
        let b = b.borrow();
        b.ready && !b.lost
    })
}

/// What the last render() did with layers.
pub fn last_stats() -> FrameStats {
    BE.with(|b| b.borrow().stats)
}

fn init_be(b: &mut Backend) -> bool {
    if b.ready {
        return true;
    }
    if b.dev.is_none() {
        rdil_core::log::error("rdil", "gpu::init() before a Direct3D 11 device was made");
        return false;
    }
    if !make_state(b) {
        return false;
    }
    b.ready = true;
    set_draw_shared(|s| s.screen_rows_up = false);
    b.lost = false;
    true
}

/// Makes the shaders and states on the device a window (or [`create_device`]) made. Safe
/// to call again; false means nothing will be drawn.
pub fn init() -> bool {
    BE.with(|b| init_be(&mut b.borrow_mut()))
}

pub fn shutdown() {
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        *b = Backend::new(b.generation);
    });
}

/// The device is gone or is about to be replaced: forget every texture. Whoever kept the
/// pixels uploads them again against the new generation.
pub fn lost() {
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        *b = Backend::new(b.generation + 1);
    });
}

/// What dil::graphics_lost() is to DIL: the backend forgets everything and the atlas its
/// pages (keeping the pixels, so nothing is rasterised twice).
fn graphics_lost() {
    lost();
    crate::font::graphics_lost();
}

/// A device with no window: what a headless host and the picture checks draw with
/// (render_to_rgba). The hardware's, or WARP if that fails or `force_warp`.
pub fn create_device(force_warp: bool) -> Option<DeviceInfo> {
    let info = BE.with(|b| make_device(&mut b.borrow_mut(), force_warp))?;
    WINDOWS.with(|w| {
        let w = &mut *w.borrow_mut();
        w.force_warp = force_warp;
        w.info = info.clone();
    });
    Some(info)
}

/// The backend made ready to draw with: its states made, when no window's first begin()
/// has done that yet.
fn ready_be(b: &mut Backend) -> bool {
    // the thread's device, when it is done and no begin() has taken it yet (DIL's be())
    if b.dev.is_none() && !b.lost && EARLY_DONE.load(std::sync::atomic::Ordering::Acquire) && early_untaken() {
        return ready_early(b);
    }
    // and what was asked for while it was made (DIL's ready_be())
    if !b.ready && b.dev.is_some() && !b.lost && init_be(b) {
        make_waiting(b);
    }
    b.ready
}

fn keep_texture(b: &mut Backend, t: Texture) -> TextureId {
    if let Some(id) = b.free_ids.pop() {
        b.textures[id as usize - 1] = t;
        id
    } else {
        b.textures.push(t);
        b.textures.len() as TextureId
    }
}

fn dxgi_format(fmt: Format) -> u32 {
    if fmt == Format::R8 { d3d::DXGI_FORMAT_R8_UNORM } else { d3d::DXGI_FORMAT_R8G8B8A8_UNORM }
}

pub fn create_texture(w: i32, h: i32, fmt: Format, pixels: Option<&[u8]>) -> TextureId {
    if w <= 0 || h <= 0 {
        return 0;
    }
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if b.dev.is_none() && device_pending() {
            let px = pixels.map_or_else(|| vec![0u8; w as usize * h as usize * fmt.bytes()], <[u8]>::to_vec);
            return keep_texture(b, Texture { tex: None, srv: None, fmt: Some(fmt), w, h, waiting: Some(px) });
        }
        if !ready_be(b) {
            return 0;
        }
        let Some(dev) = b.dev.clone() else { return 0 };
        let d = Texture2dDesc::new(w as u32, h as u32, dxgi_format(fmt), d3d::D3D11_BIND_SHADER_RESOURCE);
        let zero;
        let pixels = match pixels {
            Some(p) => p,
            None => {
                zero = vec![0u8; w as usize * h as usize * fmt.bytes()];
                &zero[..]
            }
        };
        match dev.create_texture2d(&d, Some((pixels, w as u32 * fmt.bytes() as u32))).and_then(|tex| Ok((dev.create_shader_resource_view(&tex)?, tex))) {
            Ok((srv, tex)) => keep_texture(b, Texture { tex: Some(tex), srv: Some(srv), fmt: Some(fmt), w, h, waiting: None }),
            Err(hr) => {
                complain("CreateTexture2D", hr);
                0
            }
        }
    })
}

pub fn update_texture(tex: TextureId, x: i32, y: i32, w: i32, h: i32, fmt: Format, pixels: &[u8]) {
    note_texture(tex); // a layer that drew it is stale
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        // one waiting for the device: its kept pixels are written
        if tex != 0 && tex as usize <= b.textures.len() && w > 0 && h > 0 {
            let t = &mut b.textures[tex as usize - 1];
            if let Some(px) = t.waiting.as_mut()
                && Some(fmt) == t.fmt
                && x >= 0
                && y >= 0
                && x + w <= t.w
                && y + h <= t.h
            {
                let bpp = fmt.bytes();
                for row in 0..h as usize {
                    let from = row * w as usize * bpp;
                    let to = ((y as usize + row) * t.w as usize + x as usize) * bpp;
                    px[to..to + w as usize * bpp].copy_from_slice(&pixels[from..from + w as usize * bpp]);
                }
                return;
            }
        }
        if !ready_be(b) || tex == 0 || tex as usize > b.textures.len() || w <= 0 || h <= 0 {
            return;
        }
        let t = &b.textures[tex as usize - 1];
        let (Some(t_tex), Some(ctx)) = (t.tex.as_ref(), b.ctx.as_ref()) else {
            return;
        };
        // a box outside the texture is undefined to D3D (a crash inside the driver on
        // some), where GL would only raise an error: refuse it
        if x < 0 || y < 0 || x + w > t.w || y + h > t.h {
            rdil_core::log::warning("rdil", &format!("update_texture: {w}x{h} at {x},{y} is outside the {}x{} texture", t.w, t.h));
            return;
        }
        if Some(fmt) != t.fmt {
            rdil_core::log::warning("rdil", &format!("update_texture: pixels are format {}, the texture is {}", fmt as i32, t.fmt.map_or(-1, |f| f as i32)));
            return;
        }
        ctx.update_texture(t_tex, x as u32, y as u32, w as u32, h as u32, pixels);
    });
}

/// A texture something else draws into (a video frame, a camera): RGBA, a render target
/// and a shader resource.
pub fn create_target_texture(w: i32, h: i32) -> TextureId {
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if !ready_be(b) || w <= 0 || h <= 0 {
            return 0;
        }
        let Some(dev) = b.dev.clone() else { return 0 };
        let d = Texture2dDesc::new(w as u32, h as u32, d3d::DXGI_FORMAT_R8G8B8A8_UNORM, d3d::D3D11_BIND_RENDER_TARGET | d3d::D3D11_BIND_SHADER_RESOURCE);
        match dev.create_texture2d(&d, None).and_then(|tex| Ok((dev.create_shader_resource_view(&tex)?, tex))) {
            Ok((srv, tex)) => keep_texture(b, Texture { tex: Some(tex), srv: Some(srv), fmt: Some(Format::Rgba8), w, h, waiting: None }),
            Err(hr) => {
                complain("CreateTexture2D (target)", hr);
                0
            }
        }
    })
}

/// The device, once it is there: taken from the thread that made it, if nothing drawn has
/// been yet.
pub fn native_device() -> Option<Device> {
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if ready_be(b) { b.dev.clone() } else { None }
    })
}

/// `draw` with the device, its context and the texture `tex` is (gpu::draw_into_d3d11).
pub fn draw_into(tex: TextureId, draw: impl FnOnce(&Device, &Context, &Texture2d) -> bool) -> bool {
    let of = BE.with(|b| {
        let b = b.borrow();
        let t = b.textures.get((tex as usize).checked_sub(1)?)?;
        Some((b.dev.clone()?, b.ctx.clone()?, t.tex.clone()?))
    });
    let ok = of.is_some_and(|(dev, ctx, t)| draw(&dev, &ctx, &t));
    if ok {
        note_texture(tex); // a layer that drew it is stale
    }
    ok
}

/// Gives `tex` a full chain of mipmaps from what it holds now.
pub fn make_mipmapped(tex: TextureId) -> bool {
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if !ready_be(b) || tex == 0 || tex as usize > b.textures.len() {
            return false;
        }
        let (Some(dev), Some(ctx)) = (b.dev.clone(), b.ctx.clone()) else {
            return false;
        };
        let t = &mut b.textures[tex as usize - 1];
        let Some(old) = t.tex.as_ref() else {
            return false;
        };
        if t.fmt != Some(Format::Rgba8) {
            return false;
        }
        // a texture of one level cannot grow more: a new one with the whole chain, level
        // 0 copied across, the rest made from it
        let mut d = Texture2dDesc::new(t.w as u32, t.h as u32, d3d::DXGI_FORMAT_R8G8B8A8_UNORM, d3d::D3D11_BIND_SHADER_RESOURCE | d3d::D3D11_BIND_RENDER_TARGET);
        d.mip_levels = 0;
        d.misc_flags = d3d::D3D11_RESOURCE_MISC_GENERATE_MIPS;
        match dev.create_texture2d(&d, None).and_then(|nt| Ok((dev.create_shader_resource_view(&nt)?, nt))) {
            Ok((ns, nt)) => {
                ctx.copy_region(&nt, old, None);
                ctx.generate_mips(&ns);
                t.tex = Some(nt);
                t.srv = Some(ns);
                true
            }
            Err(hr) => {
                complain("mipmapped texture", hr);
                false
            }
        }
    })
}

pub fn destroy_texture(tex: TextureId) {
    note_texture(tex); // a layer that drew it is stale
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        // an empty slot is already on free_ids: a second destroy pushed it again, and
        // two later textures shared one slot
        if !b.ready || tex == 0 || tex as usize > b.textures.len() || b.textures[tex as usize - 1].tex.is_none() {
            return;
        }
        b.textures[tex as usize - 1] = Texture::default();
        b.free_ids.push(tex);
    });
}

// ---- drawing a frame ----
/// What one draw's constants are made of.
#[derive(Clone, Copy, Default)]
struct ConstArgs<'a> {
    premul: f32,
    r8: f32,
    fx: Option<&'a EffectParams>,
    w: i32,
    h: i32,
    step_x: f32,
    step_y: f32,
    vp: Option<&'a VariantParams>,
    ce: Option<&'a CustomEffect>,
}

fn set_consts(ctx: &Context, cb: &Buffer, proj: &[f32; 4], a: ConstArgs) {
    let mut c = [0.0f32; CONSTS_FLOATS];
    c[0..4].copy_from_slice(proj);
    if let Some(vp) = a.vp {
        c[36..52].copy_from_slice(&vp.p);
    }
    c[4] = a.premul;
    c[5] = a.r8;
    if let Some(fx) = a.fx {
        c[8] = a.step_x;
        c[9] = a.step_y;
        c[10] = fx.radius;
        c[11] = fx.amount;
        for (i, shift) in [0u32, 8, 16, 24].into_iter().enumerate() {
            c[12 + i] = ((fx.color >> shift) & 0xFF) as f32 / 255.0;
        }
        c[16] = if a.w > 0 { fx.offset_x / a.w as f32 } else { 0.0 };
        c[17] = if a.h > 0 { fx.offset_y / a.h as f32 } else { 0.0 };
        if let Some(ce) = a.ce {
            c[20..36].copy_from_slice(&ce.u);
        }
    }
    ctx.write_buffer(cb, bytes_of(&c[..]));
    ctx.vs_set_constant_buffer(0, cb);
    ctx.ps_set_constant_buffer(0, cb);
}

/// Pixels of the box -> clip space, y down.
fn proj_of(x0: f32, y0: f32, x1: f32, y1: f32) -> [f32; 4] {
    [2.0 / (x1 - x0), -2.0 / (y1 - y0), -1.0 - 2.0 * x0 / (x1 - x0), 1.0 + 2.0 * y0 / (y1 - y0)]
}

/// Copies `r` of `src` (format `fmt`) into the backdrop for that format, grown as needed;
/// its view and size, for the map. Chosen by the format, not by who asks: the screen's
/// draw serves both the swap chain (BGRA) and render_to_rgba()'s target (RGBA), and a
/// copy between the two format groups is invalid.
fn copy_backdrop(b: &mut Backend, src: &Texture2d, fmt: u32, r: &BackdropRegion) -> Option<(ShaderResourceView, i32, i32)> {
    let (dev, ctx) = (b.dev.clone()?, b.ctx.clone()?);
    let mut pick = None;
    for (i, k) in b.backdrop.iter().enumerate() {
        if k.tex.is_some() && k.fmt == fmt {
            pick = Some(i);
        }
    }
    for (i, k) in b.backdrop.iter().enumerate() {
        if pick.is_none() && k.tex.is_none() {
            pick = Some(i);
        }
    }
    let d = &mut b.backdrop[pick.unwrap_or(0)]; // a fourth format: there are three
    if d.tex.is_none() || d.w < r.w || d.h < r.h || d.fmt != fmt {
        if d.fmt != fmt {
            // its size was the other format's texture's
            d.w = 0;
            d.h = 0;
        }
        let w = (d.w.max(r.w) + 63) & !63;
        let h = (d.h.max(r.h) + 63) & !63;
        let td = Texture2dDesc::new(w as u32, h as u32, fmt, d3d::D3D11_BIND_SHADER_RESOURCE);
        *d = Backdrop::default();
        match dev.create_texture2d(&td, None).and_then(|tex| Ok((dev.create_shader_resource_view(&tex)?, tex))) {
            Ok((srv, tex)) => *d = Backdrop { tex: Some(tex), srv: Some(srv), w, h, fmt },
            Err(hr) => {
                complain("backdrop texture", hr);
                return None;
            }
        }
    }
    ctx.copy_region(d.tex.as_ref()?, src, Some((r.x as u32, r.y as u32, r.w as u32, r.h as u32)));
    Some((d.srv.clone()?, d.w, d.h))
}

/// The blend state for a fixed-function blend mode; Normal is blend_on.
fn blend_for(b: &mut Backend, m: BlendMode) -> Option<d3d::BlendState> {
    let on = b.state.as_ref()?.blend_on.clone();
    if m == BlendMode::Normal || blend_needs_shader(m) {
        return Some(on);
    }
    let i = m as usize;
    if b.blend_modes.len() <= i {
        b.blend_modes.resize(i + 1, None);
    }
    if b.blend_modes[i].is_none() {
        let mut r = blend_desc(true);
        if let Some((ps, pd)) = porter_duff(m) {
            // the Porter-Duff modes: the same factors for alpha
            let f = |k: BlendFactor| match k {
                BlendFactor::Zero => d3d::D3D11_BLEND_ZERO,
                BlendFactor::One => d3d::D3D11_BLEND_ONE,
                BlendFactor::SrcAlpha => d3d::D3D11_BLEND_SRC_ALPHA,
                BlendFactor::OneMinusSrcAlpha => d3d::D3D11_BLEND_INV_SRC_ALPHA,
                BlendFactor::DstAlpha => d3d::D3D11_BLEND_DEST_ALPHA,
                BlendFactor::OneMinusDstAlpha => d3d::D3D11_BLEND_INV_DEST_ALPHA,
            };
            r.src = f(ps);
            r.dest = f(pd);
            r.src_alpha = f(ps);
            r.dest_alpha = f(pd);
        } else {
            match m {
                BlendMode::Add => {
                    r.src = d3d::D3D11_BLEND_ONE;
                    r.dest = d3d::D3D11_BLEND_ONE;
                    r.dest_alpha = d3d::D3D11_BLEND_ONE;
                }
                BlendMode::Multiply => {
                    r.src = d3d::D3D11_BLEND_DEST_COLOR;
                    r.dest = d3d::D3D11_BLEND_INV_SRC_ALPHA;
                }
                BlendMode::Screen => {
                    r.src = d3d::D3D11_BLEND_ONE;
                    r.dest = d3d::D3D11_BLEND_INV_SRC_COLOR;
                }
                _ => {
                    // Lighten
                    r.src = d3d::D3D11_BLEND_ONE;
                    r.dest = d3d::D3D11_BLEND_ONE;
                    r.op = d3d::D3D11_BLEND_OP_MAX;
                }
            }
        }
        match b.dev.as_ref()?.create_blend_state(&r) {
            Ok(s) => b.blend_modes[i] = Some(s),
            Err(hr) => {
                complain("blend state", hr);
                return Some(on);
            }
        }
    }
    b.blend_modes[i].clone()
}

/// The sampler a command's Sampler asks for.
fn sampler_for(b: &mut Backend, s: Sampler) -> Option<d3d::SamplerState> {
    let linear = b.state.as_ref()?.sampler.clone();
    if s == Sampler::Linear {
        return Some(linear);
    }
    let nearest = s == Sampler::Nearest;
    let dev = b.dev.clone()?;
    let slot = if nearest { &mut b.sampler_point } else { &mut b.sampler_mip };
    if slot.is_none() {
        match dev.create_sampler_state(if nearest { d3d::D3D11_FILTER_MIN_MAG_MIP_POINT } else { d3d::D3D11_FILTER_MIN_MAG_MIP_LINEAR }, if nearest { 0.0 } else { d3d::D3D11_FLOAT32_MAX }) {
            Ok(made) => *slot = Some(made),
            Err(hr) => {
                complain("sampler", hr);
                return Some(linear);
            }
        }
    }
    slot.clone()
}

fn fx_vert(x: f32, y: f32, u: f32, v: f32) -> DrawVert {
    DrawVert { pos: Vec2 { x, y }, uv: Vec2 { x: u, y: v }, col: 0xFFFF_FFFF }
}

/// The quad an effect pass is drawn with: the whole of a target.
fn draw_fx_quad(b: &mut Backend, w: i32, h: i32) {
    let (Some(dev), Some(ctx)) = (b.dev.clone(), b.ctx.clone()) else {
        return;
    };
    let (w, h) = (w as f32, h as f32);
    let q = [fx_vert(0.0, 0.0, 0.0, 0.0), fx_vert(w, 0.0, 1.0, 0.0), fx_vert(w, h, 1.0, 1.0), fx_vert(w, h, 1.0, 1.0), fx_vert(0.0, h, 0.0, 1.0), fx_vert(0.0, 0.0, 0.0, 0.0)];
    if !ensure_buffer(&dev, &mut b.fx_vbo, size_of_val(&q), d3d::D3D11_BIND_VERTEX_BUFFER) {
        return;
    }
    let Some(vbo) = b.fx_vbo.as_ref() else { return };
    ctx.write_buffer(vbo, bytes_of(&q[..]));
    ctx.ia_set_vertex_buffer(vbo, 20);
    ctx.ia_set_triangle_list();
    ctx.draw(6, 0);
}

fn full_scissor(ctx: &Context, w: i32, h: i32) {
    ctx.rs_set_scissor(Rect { left: 0, top: 0, right: w, bottom: h });
}

/// Only the damage is drawn, so it is cleared first, as begin() would have cleared the
/// whole target.
fn clear_damage(ctx: &Context, screen: &RenderTargetView) {
    let sh = draw_shared();
    if !sh.partial || !sh.partial_clear {
        return;
    }
    let r = Rect { left: f2i(sh.damage.x0.floor()), top: f2i(sh.damage.y0.floor()), right: f2i(sh.damage.x1.ceil()), bottom: f2i(sh.damage.y1.ceil()) };
    ctx.clear_view(screen, sh.clear, r);
}

/// The pass that is the screen's: the only one, with no layer in the app.
#[inline(always)]
fn on_screen(pass: usize) -> bool {
    !DrawList::layered() || pass == 0
}

/// A layer drawn back.
#[inline(always)]
fn from_layer(c: &DrawCmd) -> bool {
    DrawList::layered() && c.tex_pass >= 0
}

/// Draws the frame into `screen`, the target of pass 0.
fn render_into(b: &mut Backend, dl: &DrawList, screen: &RenderTargetView, fb_w: i32, fb_h: i32) {
    if !b.ready || b.lost || fb_w <= 0 || fb_h <= 0 {
        return;
    }
    let (Some(dev), Some(ctx)) = (b.dev.clone(), b.ctx.clone()) else {
        return;
    };
    let (vtx, idx) = (dl.vertices(), dl.indices());
    if idx.is_empty() {
        // nothing drawn is still a frame: what was in the damage has gone
        clear_damage(&ctx, screen);
        return;
    }
    if !ensure_buffer(&dev, &mut b.vbo, size_of_val(vtx), d3d::D3D11_BIND_VERTEX_BUFFER) || !ensure_buffer(&dev, &mut b.ibo, size_of_val(idx), d3d::D3D11_BIND_INDEX_BUFFER) {
        return;
    }
    let (Some(vbo), Some(ibo)) = (b.vbo.clone(), b.ibo.clone()) else {
        return;
    };
    ctx.write_buffer(&vbo, bytes_of(vtx));
    ctx.write_buffer(&ibo, bytes_of(idx));
    // (the states, each a counted reference of its own: nothing below borrows `b` for them)
    let Some(st) = b.state.as_ref() else { return };
    let (vs, ps_main, cb, blend_on, blend_off, depth_off, sampler, white) = (st.vs.clone(), st.ps_main.clone(), st.cb.clone(), st.blend_on.clone(), st.blend_off.clone(), st.depth_off.clone(), st.sampler.clone(), st.white.clone());
    ctx.ia_set_input_layout(&st.layout);
    ctx.ia_set_triangle_list();
    ctx.vs_set_shader(&vs);
    ctx.rs_set_state(&st.raster);
    ctx.om_set_depth_stencil_state(&depth_off, 0);
    ctx.ps_set_sampler(0, &sampler);
    ctx.om_set_blend_state(&blend_on);
    let passes = dl.passes();
    let cmds = dl.commands();
    // (without a layer in the app the rest of this is not in it: DrawList::layered)
    let n = if DrawList::layered() { passes.len() } else { passes.len().min(1) };
    for t in &mut b.targets {
        t.busy = false;
    }
    b.stats = FrameStats::default();
    // The frame's plan (draw::LayerPlan): which commands each pass holds, what draws each
    // back, every layer's key (the same as gl.rs's) and the depths there are, deepest
    // first -- worked out once, by the damage tracker when it ran, and kept between frames
    // so a frame allocates nothing.
    let mut plan = take_layer_plan(dl);
    // last frame's texture for every layer whose key holds, found by what drew it rather
    // than by its number this frame
    if DrawList::layered() {
        match_layers_in(dl, &mut plan, &mut b.cache, &mut b.targets);
    }
    let LayerPlan { of_pass, back_by, key, made, hit, levels, .. } = &mut plan;
    let sh = draw_shared();
    let plain = ConstArgs::default();
    for &level in levels.iter() {
        for pi in 0..n {
            let p = passes[pi];
            if p.depth != level {
                continue;
            }
            if hit[pi] {
                b.stats.layers_cached += 1;
                continue;
            }
            if !on_screen(pi) {
                b.stats.layers_drawn += 1;
            }
            let (mut vw, mut vh) = (fb_w, fb_h);
            let proj;
            let mut stencil_ok = false; // this pass's target has a stencil
            if on_screen(pi) {
                ctx.om_set_render_target(Some(screen), None);
                proj = proj_of(0.0, 0.0, fb_w as f32, fb_h as f32);
                clear_damage(&ctx, screen);
            } else {
                // layer.textureSize: a texture of its own size, the box drawn scaled to
                // fill it
                vw = if p.tex_w > 0 { p.tex_w } else { f2i(p.box_.x1 - p.box_.x0 + 0.5) };
                vh = if p.tex_h > 0 { p.tex_h } else { f2i(p.box_.y1 - p.box_.y0 + 0.5) };
                let ti = take_target(b, vw, vh, false);
                made[pi] = ti;
                if ti < 0 {
                    continue;
                }
                proj = proj_of(p.box_.x0, p.box_.y0, p.box_.x1, p.box_.y1);
                let t = &mut b.targets[ti as usize];
                // stencil-then-cover fills count in a stencil of the layer's own, from 0
                stencil_ok = p.stencil && attach_stencil(&dev, t);
                if let (true, Some(dsv)) = (stencil_ok, t.dsv.as_ref()) {
                    ctx.om_set_render_target(Some(&t.rtv), Some(dsv));
                    ctx.clear_stencil(dsv);
                } else {
                    ctx.om_set_render_target(Some(&t.rtv), None);
                }
                ctx.clear_render_target_view(&t.rtv, [0.0; 4]);
            }
            ctx.rs_set_viewport(vw as f32, vh as f32);
            ctx.ia_set_vertex_buffer(&vbo, 20);
            ctx.ia_set_index_buffer(&ibo);
            ctx.ps_set_shader(&ps_main);
            ctx.om_set_blend_state(&blend_on);
            let (mut last_premul, mut last_r8) = (-1.0f32, -1.0f32);
            let mut consts_set = false; // the pass's projection is in the buffer
            let mut bound_sampler = Sampler::Linear;
            // Bound already, so a run of commands on one texture and one scissor -- most of
            // a screen -- sets neither again (as gl.rs); None while what is bound is not
            // what the last ordinary command bound.
            let mut bound_srv: Option<ShaderResourceView> = None;
            let mut last_sc: Option<Rect> = None;
            // box pixels to target pixels: 1 unless the layer has a texture size of its own
            let kx = if on_screen(pi) { 1.0 } else { vw as f32 / (p.box_.x1 - p.box_.x0) };
            let ky = if on_screen(pi) { 1.0 } else { vh as f32 / (p.box_.y1 - p.box_.y0) };
            let (ox, oy) = if on_screen(pi) { (0.0, 0.0) } else { (p.box_.x0, p.box_.y0) };
            // this pass's commands only
            for &ci in &of_pass[pi] {
                let cmd: &DrawCmd = &cmds[ci as usize];
                if cmd.elem_count == 0 || cmd.clip.empty() {
                    continue;
                }
                // a fill by stencil and cover where there is no stencil would cover its
                // whole box: not drawn at all instead
                if cmd.stencil != StencilMode::None && !stencil_ok {
                    continue;
                }
                // whole pixels, rounded outward (see gl.rs)
                let mut fx0 = ((cmd.clip.x0 - ox) * kx).floor();
                let mut fx1 = ((cmd.clip.x1 - ox) * kx).ceil();
                let mut fy0 = ((cmd.clip.y0 - oy) * ky).floor();
                let mut fy1 = ((cmd.clip.y1 - oy) * ky).ceil();
                // the screen's commands only inside the damage
                if on_screen(pi) && sh.partial {
                    fx0 = fx0.max(sh.damage.x0.floor());
                    fx1 = fx1.min(sh.damage.x1.ceil());
                    fy0 = fy0.max(sh.damage.y0.floor());
                    fy1 = fy1.min(sh.damage.y1.ceil());
                }
                // (written as DIL's test is, so a NaN edge draws as it does there)
                if fx1 <= fx0 || fy1 <= fy0 {
                    continue;
                }
                let sc = Rect { left: f2i(fx0), top: f2i(fy0), right: f2i(fx1), bottom: f2i(fy1) };
                if last_sc != Some(sc) {
                    ctx.rs_set_scissor(sc);
                    last_sc = Some(sc);
                }
                let srv: ShaderResourceView;
                let (mut premul, mut r8) = (0.0f32, 0.0f32);
                if from_layer(cmd) {
                    let ti = made.get(cmd.tex_pass as usize).copied().unwrap_or(-1);
                    if ti < 0 {
                        continue;
                    }
                    srv = b.targets[ti as usize].srv.clone();
                    premul = 1.0;
                } else {
                    let t = if cmd.tex != 0 { b.textures.get(cmd.tex as usize - 1) } else { None };
                    match t.and_then(|t| t.srv.as_ref().map(|s| (s, t.fmt))) {
                        Some((s, fmt)) => {
                            srv = s.clone();
                            r8 = if fmt == Some(Format::R8) { 1.0 } else { 0.0 };
                        }
                        None => srv = white.clone(),
                    }
                }
                if cmd.sampler != bound_sampler {
                    if let Some(smp) = sampler_for(b, cmd.sampler) {
                        ctx.ps_set_sampler(0, &smp);
                    }
                    bound_sampler = cmd.sampler;
                }
                // A layer drawn back with a blend mode that reads the backdrop: the
                // target under it copied, bound second, and the BlendShader drawing the
                // finished pixels, blending off.
                if from_layer(cmd) && blend_needs_shader(cmd.blend) {
                    // (the copy and the two textures below bind their own)
                    bound_srv = None;
                    last_sc = None;
                    let bps = variant_ps(b, Variant::BlendShader);
                    let q = idx[cmd.idx_offset as usize] as usize;
                    let corner = |i: usize| {
                        let v = vtx[i].pos;
                        Vec2 { x: (v.x - ox) * kx, y: (v.y - oy) * ky }
                    };
                    let src = if on_screen(pi) { screen.texture() } else { Some(b.targets[made[pi] as usize].tex.clone()) };
                    let mut drawn = false;
                    if let (Some(bps), Some(src)) = (bps, src)
                        && let Some(br) = backdrop_region(corner(q), corner(q + 1), corner(q + 3), f2i(fx0), f2i(fy0), f2i(fx1), f2i(fy1), vw, vh)
                    {
                        let f = if on_screen(pi) { src.desc().format } else { d3d::DXGI_FORMAT_R8G8B8A8_UNORM };
                        if let Some((bsrv, cw, ch)) = copy_backdrop(b, &src, f, &br) {
                            let bvp = backdrop_params(cmd.blend, corner(q), corner(q + 1), corner(q + 3), &br, cw, ch, false);
                            ctx.ps_set_shader(&bps);
                            set_consts(&ctx, &cb, &proj, ConstArgs { premul, r8, vp: Some(&bvp), ..plain });
                            consts_set = false;
                            ctx.ps_set_shader_resources(0, &[Some(&srv), Some(&bsrv)]);
                            ctx.om_set_blend_state(&blend_off);
                            ctx.draw_indexed(cmd.elem_count, cmd.idx_offset, 0);
                            ctx.om_set_blend_state(&blend_on);
                            ctx.ps_set_shader_resources(0, &[None, None]);
                            ctx.ps_set_shader(&ps_main);
                            drawn = true;
                        }
                    }
                    if drawn {
                        continue;
                    }
                }
                // a shader variant: its own pixel shader and parameters for this one
                // command, then the main shader and constants again
                let vps = if cmd.variant != Variant::None { variant_ps(b, cmd.variant) } else { None };
                let vparams = if vps.is_some() && cmd.vparams >= 0 { dl.variant_params().get(cmd.vparams as usize) } else { None };
                if let Some(vps) = vps.as_ref() {
                    ctx.ps_set_shader(vps);
                    set_consts(&ctx, &cb, &proj, ConstArgs { premul, r8, vp: vparams, ..plain });
                    consts_set = false; // the next ordinary command writes them again
                } else if !consts_set || premul != last_premul || r8 != last_r8 {
                    set_consts(&ctx, &cb, &proj, ConstArgs { premul, r8, ..plain });
                    last_premul = premul;
                    last_r8 = r8;
                    consts_set = true;
                }
                if !bound_srv.as_ref().is_some_and(|s| s.same(&srv)) {
                    ctx.ps_set_shader_resources(0, &[Some(&srv)]);
                    bound_srv = Some(srv);
                }
                // a variant's second texture: the layer tagged tex1, at t1; white where
                // there is none
                let t1_bound = vps.is_some() && cmd.tex1.is_some();
                if t1_bound {
                    let sp = dl.pass_of(cmd.tex1);
                    let ti = if sp > 0 { made.get(sp as usize).copied().unwrap_or(-1) } else { -1 };
                    let t1 = if ti >= 0 { &b.targets[ti as usize].srv } else { &white };
                    ctx.ps_set_shader_resources(1, &[Some(t1)]);
                }
                // layer.blendMode: a blend state for this one command
                let mut blended = cmd.blend != BlendMode::Normal && !blend_needs_shader(cmd.blend);
                if blended {
                    if let Some(s) = blend_for(b, cmd.blend) {
                        ctx.om_set_blend_state(&s);
                    }
                } else if vps.is_some()
                    && cmd.variant == Variant::LcdText
                    && let Some(lcd) = blend_lcd(b)
                {
                    ctx.om_set_blend_state(&lcd);
                    blended = true; // blend_on again after it
                }
                // stencil-then-cover: the counting writes no colour
                let ss = stencil_state(b, cmd.stencil);
                let counting = cmd.stencil == StencilMode::FillNonZero || cmd.stencil == StencilMode::FillEvenOdd;
                if cmd.stencil != StencilMode::None && ss.is_none() {
                    continue;
                }
                if let Some(ss) = ss.as_ref() {
                    ctx.om_set_depth_stencil_state(ss, 0);
                    if counting && let Some(nc) = blend_no_colour(b) {
                        ctx.om_set_blend_state(&nc);
                    }
                }
                ctx.draw_indexed(cmd.elem_count, cmd.idx_offset, 0);
                if ss.is_some() {
                    ctx.om_set_depth_stencil_state(&depth_off, 0);
                    if counting {
                        ctx.om_set_blend_state(&blend_on);
                    }
                }
                if blended {
                    ctx.om_set_blend_state(&blend_on);
                }
                if t1_bound {
                    ctx.ps_set_shader_resources(1, &[None]);
                }
                if vps.is_some() {
                    ctx.ps_set_shader(&ps_main);
                }
            }
            if bound_sampler != Sampler::Linear {
                ctx.ps_set_sampler(0, &sampler);
            }
        }
        if level == 0 {
            continue;
        }
        // The effects on the layers just finished: each layer's own command drawing it
        // back (back_by), not every command at every level.
        for lp in 1..n {
            if passes[lp].depth != level || back_by[lp] < 0 {
                continue;
            }
            let cmd = &cmds[back_by[lp] as usize];
            if cmd.tex_pass < 0 || !cmd.effect.any() {
                continue;
            }
            let tp = cmd.tex_pass as usize;
            if tp >= n || passes[tp].depth != level || hit[tp] {
                continue;
            }
            let si = made[tp];
            if si < 0 {
                continue;
            }
            let fx = cmd.effect;
            let pr = if fx.kind == EffectKind::Custom { custom_ps(b, dl.shader(fx.program)) } else { effect_ps(b, fx.kind) };
            let Some(pr) = pr else { continue };
            let (tw, th) = (b.targets[si as usize].w, b.targets[si as usize].h);
            ctx.om_set_blend_state(&blend_off);
            // a ShaderEffect's numbers and own textures
            let ce = if fx.kind == EffectKind::Custom && fx.custom >= 0 { dl.customs().get(fx.custom as usize) } else { None };
            // a target bound, cleared and sized, a shader and an effect's constants set
            // (w x h is what the pass was asked for; the target itself is no more than 4096)
            let into = |b: &Backend, ti: i32, w: i32, h: i32, ps: &PixelShader, a: ConstArgs| {
                let t = &b.targets[ti as usize];
                ctx.om_set_render_target(Some(&t.rtv), None);
                ctx.clear_render_target_view(&t.rtv, [0.0; 4]);
                ctx.rs_set_viewport(w as f32, h as f32);
                full_scissor(&ctx, w, h);
                ctx.ps_set_shader(ps);
                set_consts(&ctx, &cb, &proj_of(0.0, 0.0, w as f32, h as f32), ConstArgs { w, h, ..a });
            };
            let size_of_target = |b: &Backend, ti: i32| (b.targets[ti as usize].w, b.targets[ti as usize].h);
            let bind = |b: &Backend, ti: i32| ctx.ps_set_shader_resources(0, &[Some(&b.targets[ti as usize].srv)]);
            let result;
            if fx.kind == EffectKind::Blur || fx.kind == EffectKind::Shadow {
                let Some(blur) = effect_ps(b, EffectKind::Blur) else {
                    ctx.om_set_blend_state(&blend_on);
                    continue;
                };
                // wider still: on a copy halved and halved again until the blur fits its
                // taps; see gl.rs
                let mut want = if fx.radius >= 8.0 { 2 } else { 1 }; // under it, a half-size copy is levels off
                while want < 16 && fx.radius * BLUR_REACH / want as f32 > 24.0 {
                    want *= 2;
                }
                let (mut src, mut sw, mut sh_, mut got) = (si, tw, th, 1);
                while got * 2 < want {
                    let (dw, dh) = ((sw + 1) / 2, (sh_ + 1) / 2);
                    let d = take_target(b, dw, dh, false);
                    if d < 0 {
                        break;
                    }
                    let copy = EffectParams { kind: EffectKind::Blur, ..EffectParams::default() };
                    into(b, d, dw, dh, &blur, ConstArgs { fx: Some(&copy), ..plain });
                    bind(b, src);
                    draw_fx_quad(b, dw, dh);
                    src = d;
                    sw = dw;
                    sh_ = dh;
                    got *= 2;
                }
                let half = want > 1;
                let bw = if half { (sw + 1) / 2 } else { sw };
                let bh = if half { (sh_ + 1) / 2 } else { sh_ };
                let k = (if half { got * 2 } else { 1 }) as f32;
                let across = take_target(b, bw, bh, false);
                let down = if across >= 0 { take_target(b, bw, bh, false) } else { -1 };
                if down < 0 {
                    ctx.om_set_blend_state(&blend_on);
                    continue;
                }
                let b1 = EffectParams { kind: EffectKind::Blur, radius: fx.radius / k, ..fx };
                into(b, across, bw, bh, &blur, ConstArgs { fx: Some(&b1), step_x: (if half { 2.0 } else { 1.0 }) / sw as f32, ..plain });
                bind(b, src);
                draw_fx_quad(b, bw, bh);
                into(b, down, bw, bh, &blur, ConstArgs { fx: Some(&b1), step_y: 1.0 / bh as f32, ..plain });
                bind(b, across);
                draw_fx_quad(b, bw, bh);
                if fx.kind == EffectKind::Blur {
                    result = down;
                } else {
                    let out = take_target(b, tw, th, false);
                    if out < 0 {
                        ctx.om_set_blend_state(&blend_on);
                        continue;
                    }
                    let (ow, oh) = size_of_target(b, out);
                    into(b, out, ow, oh, &pr, ConstArgs { fx: Some(&fx), ce, ..plain });
                    bind(b, down);
                    draw_fx_quad(b, tw, th);
                    // the layer itself over it, premultiplied onto premultiplied
                    ctx.om_set_blend_state(&blend_on);
                    ctx.ps_set_shader(&ps_main);
                    set_consts(&ctx, &cb, &proj_of(0.0, 0.0, tw as f32, th as f32), ConstArgs { premul: 1.0, ..plain });
                    bind(b, si);
                    draw_fx_quad(b, tw, th);
                    result = out;
                }
            } else {
                let out = take_target(b, tw, th, false);
                if out < 0 {
                    ctx.om_set_blend_state(&blend_on);
                    continue;
                }
                let (ow, oh) = size_of_target(b, out);
                into(b, out, ow, oh, &pr, ConstArgs { fx: Some(&fx), ce, ..plain });
                bind(b, si);
                // Its own textures at t1..t3: an Image's picture, or the layer its item
                // was drawn into; white where there is none. Its vertex stage over its
                // mesh, when it has one.
                let cvs = ce.filter(|ce| ce.vertex >= 0).and_then(|ce| custom_vs(b, dl.shader(ce.vertex)));
                if let Some(ce) = ce {
                    let mut ex = [&white, &white, &white];
                    for k in 0..3 {
                        let own = if ce.tex[k] != 0 { b.textures.get(ce.tex[k] as usize - 1).and_then(|t| t.srv.as_ref()) } else { None };
                        if let Some(own) = own {
                            ex[k] = own;
                        } else if ce.key[k].is_some() {
                            let sp = dl.pass_of(ce.key[k]);
                            let ti = if sp > 0 { made.get(sp as usize).copied().unwrap_or(-1) } else { -1 };
                            if ti >= 0 {
                                ex[k] = &b.targets[ti as usize].srv;
                            }
                        }
                    }
                    ctx.ps_set_shader_resources(1, &[Some(ex[0]), Some(ex[1]), Some(ex[2])]);
                }
                if let (Some(cvs), Some(ce)) = (cvs, ce) {
                    // dil_Matrix: dp to clip space over the target, y down, column-major as GL's
                    let mut m = [2.0 / tw as f32, 0.0, 0.0, 0.0, 0.0, -2.0 / th as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 1.0, 0.0, 1.0];
                    scale_columns_dp(&mut m, ce.dp);
                    if ensure_buffer(&dev, &mut b.cb_vs, size_of_val(&m), d3d::D3D11_BIND_CONSTANT_BUFFER)
                        && let Some(cb_vs) = b.cb_vs.as_ref()
                    {
                        ctx.write_buffer(cb_vs, bytes_of(&m[..]));
                        ctx.vs_set_constant_buffer(1, cb_vs);
                    }
                    let mut mesh = Vec::new();
                    effect_mesh(ce, tw, th, &mut mesh);
                    let vtx_mesh: Vec<DrawVert> = mesh.as_chunks::<4>().0.iter().map(|q| fx_vert(q[0], q[1], q[2], q[3])).collect();
                    if ensure_buffer(&dev, &mut b.mesh_vbo, size_of_val(&vtx_mesh[..]), d3d::D3D11_BIND_VERTEX_BUFFER)
                        && let Some(mesh_vbo) = b.mesh_vbo.as_ref()
                    {
                        ctx.write_buffer(mesh_vbo, bytes_of(&vtx_mesh[..]));
                        ctx.ia_set_vertex_buffer(mesh_vbo, 20);
                        ctx.ia_set_triangle_list();
                        ctx.vs_set_shader(&cvs);
                        ctx.draw(vtx_mesh.len() as u32, 0);
                        ctx.vs_set_shader(&vs);
                    }
                } else {
                    draw_fx_quad(b, tw, th);
                }
                if ce.is_some() {
                    ctx.ps_set_shader_resources(1, &[None, None, None]);
                }
                result = out;
            }
            made[tp] = result;
            b.stats.effect_passes += 1;
            ctx.om_set_blend_state(&blend_on);
            // the next pass draws from the frame's own buffers again
            ctx.ia_set_vertex_buffer(&vbo, 20);
            ctx.ia_set_index_buffer(&ibo);
        }
        // layer.mipmap: the finished texture copied into one with a mip chain, which is
        // then made, before the level above draws it back. A cached one has them already.
        for pi in 1..n {
            if passes[pi].depth != level || !passes[pi].mipmap || hit[pi] || made[pi] < 0 {
                continue;
            }
            let src = made[pi] as usize;
            let dst = take_target(b, b.targets[src].w, b.targets[src].h, true);
            if dst < 0 {
                continue;
            }
            ctx.om_set_render_target(None, None);
            ctx.copy_region(&b.targets[dst as usize].tex, &b.targets[src].tex, None);
            ctx.generate_mips(&b.targets[dst as usize].srv);
            made[pi] = dst;
        }
    }
    for pi in 1..n {
        if hit[pi] || made[pi] < 0 {
            continue;
        }
        b.cache[pi].key = key[pi];
        b.cache[pi].target = made[pi];
        b.targets[made[pi] as usize].held = true;
    }
    give_layer_plan(plan);
    trim_targets(b);
    // nothing left bound that a later draw might sample as its own target
    ctx.ps_set_shader_resources(0, &[None]);
    ctx.om_set_render_target(Some(screen), None);
}

/// Draws one frame into the window begin() made the target.
pub fn render(dl: &DrawList, fb_w: i32, fb_h: i32) {
    run_before_render(); // the atlas's pending rows
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if let Some(screen) = b.screen_rtv.clone() {
            render_into(b, dl, &screen, fb_w, fb_h);
        }
    });
}

/// Draws `dl` into a w x h texture of its own, and reads it back: `rgba` gets w * h * 4
/// bytes, rows top to bottom, straight (not premultiplied) alpha.
pub fn render_to_rgba(dl: &DrawList, w: i32, h: i32, rgba: &mut Vec<u8>) -> bool {
    run_before_render(); // the atlas's pending rows
    rgba.clear();
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if !b.ready || b.lost || w <= 0 || h <= 0 || w > 8192 || h > 8192 {
            return false;
        }
        let (Some(dev), Some(ctx)) = (b.dev.clone(), b.ctx.clone()) else {
            return false;
        };
        let mut d = Texture2dDesc::new(w as u32, h as u32, d3d::DXGI_FORMAT_R8G8B8A8_UNORM, d3d::D3D11_BIND_RENDER_TARGET);
        let Ok(tex) = dev.create_texture2d(&d, None) else {
            return false;
        };
        let Ok(rtv) = dev.create_render_target_view(&tex) else {
            return false;
        };
        ctx.clear_render_target_view(&rtv, [0.0; 4]);
        ctx.rs_set_viewport(w as f32, h as f32);
        render_into(b, dl, &rtv, w, h);
        d.usage = d3d::D3D11_USAGE_STAGING;
        d.bind_flags = 0;
        d.cpu_access_flags = d3d::D3D11_CPU_ACCESS_READ;
        let Ok(stage) = dev.create_texture2d(&d, None) else {
            return false;
        };
        ctx.copy_resource(&stage, &tex);
        let wu = w as usize;
        rgba.resize(wu * h as usize * 4, 0);
        let ok = ctx.read_rows(&stage, |y, src| {
            let dst = &mut rgba[y * wu * 4..(y + 1) * wu * 4];
            for x in 0..wu {
                // drawn premultiplied; the caller wants straight alpha
                let a = src[x * 4 + 3] as i32;
                if a == 0 {
                    dst[x * 4..x * 4 + 4].fill(0);
                    continue;
                }
                for c in 0..3 {
                    dst[x * 4 + c] = ((src[x * 4 + c] as i32 * 255 + a / 2) / a).min(255) as u8;
                }
                dst[x * 4 + 3] = a as u8;
            }
        });
        if !ok {
            rgba.clear();
        }
        ok
    })
}

// ---- windows ----
fn make_swap(b: &mut Backend, t: &mut WindowTarget) -> bool {
    t.presented = 0; // new buffers: their pixels are unknown
    t.release_swap();
    // the composition device: the backend's, shared, made with the first window that needs
    // one (and again with the device, which takes the backend with it)
    if t.transparent
        && b.comp.is_none()
        && let Some(dev) = b.dev.as_ref()
    {
        match d3d::CompositionDevice::new(dev) {
            Ok(c) => b.comp = Some(c),
            Err(hr) => {
                complain("DirectComposition", hr);
                return false;
            }
        }
    }
    let (Some(dev), Some(factory)) = (b.dev.as_ref(), b.factory.as_ref()) else {
        return false;
    };
    if t.transparent {
        let Some(comp) = b.comp.as_ref() else { return false };
        let swap = match factory.create_swap_chain_for_composition(dev, t.w as u32, t.h as u32) {
            Ok(s) => s,
            Err(hr) => {
                complain("CreateSwapChainForComposition", hr);
                return false;
            }
        };
        // made again with the device: the old one's target still holds the window, which
        // takes only one
        t.comp = None;
        match comp.show(t.hwnd, &swap) {
            Ok(c) => {
                t.comp = Some(c);
                t.swap = Some(swap);
                true
            }
            Err(hr) => {
                complain("DirectComposition", hr);
                false
            }
        }
    } else {
        // The main window's (the one that paces the loop) says when the display can take a
        // frame, where the system takes the flag (DIL_NO_WAITABLE=1: not asked). Two frames
        // in flight at most, not one, as DIL measured on a 180 Hz display
        // (tools/dil-pacing/win_vsync_probe.cpp, 2026-12-22):
        //   paced inside Present (no flag): shown 4 periods after it began, even;
        //   latency 2: shown 2 periods after, even up to a frame that takes the whole period;
        //   latency 1: 1 period after, but only while a frame takes under ~60% of the
        //     period -- past that every other frame misses its refresh (14-39% of frames a
        //     period off), which is what made an app's elastic scroll bumpy when this was
        //     first tried with 1.
        // DIL_FRAME_LATENCY=1 asks for 1 all the same (a display slow enough for the app's
        // frames).
        let waitable = t.vsync && std::env::var_os("DIL_NO_WAITABLE").is_none();
        let latency = if std::env::var("DIL_FRAME_LATENCY").is_ok_and(|v| v.trim() == "1") { 1 } else { 2 };
        let flag = d3d::DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
        let mut made = Err(d3d::E_FAIL);
        t.swap_flags = 0;
        if waitable {
            made = factory.create_swap_chain_for_hwnd(dev, t.hwnd, t.w as u32, t.h as u32, flag);
            if made.is_ok() {
                t.swap_flags = flag;
            }
        }
        if made.is_err() {
            made = factory.create_swap_chain_for_hwnd(dev, t.hwnd, t.w as u32, t.h as u32, 0);
        }
        match made {
            Ok(s) => {
                if t.swap_flags != 0 {
                    t.frame_wait = s.frame_wait(latency);
                    t.frame_latency = latency;
                }
                t.swap = Some(s);
                factory.make_window_association(t.hwnd, d3d::DXGI_MWA_NO_ALT_ENTER | d3d::DXGI_MWA_NO_WINDOW_CHANGES);
                true
            }
            Err(hr) => {
                complain("CreateSwapChainForHwnd", hr);
                false
            }
        }
    }
}

fn make_rtv(b: &Backend, t: &mut WindowTarget) -> bool {
    t.rtv = None;
    let (Some(dev), Some(swap)) = (b.dev.as_ref(), t.swap.as_ref()) else {
        return false;
    };
    match swap.back_buffer().and_then(|back| dev.create_render_target_view(&back)) {
        Ok(rtv) => {
            t.rtv = Some(rtv);
            true
        }
        Err(hr) => {
            complain("back buffer", hr);
            false
        }
    }
}

/// The adapter's description once the device is made ("Direct3D 11 (...)"), else "".
pub fn device_text() -> String {
    WINDOWS.with(|w| w.borrow().info.text.clone())
}

fn keep_window(ws: &mut Windows, t: WindowTarget) -> WindowId {
    ws.slots.push(Some(t));
    WindowId(ws.slots.len() as u32)
}

fn new_target(hwnd: Hwnd, w: i32, h: i32, vsync: bool, transparent: bool) -> WindowTarget {
    WindowTarget { hwnd, swap: None, rtv: None, w, h, vsync, transparent, comp: None, presented: 0, swap_flags: 0, frame_wait: None, frame_token: false, occluded: false, frame_latency: 1 }
}

/// The device (hardware, or WARP if that fails or `force_warp`) and the main window's
/// swap chain; `w` x `h` is the window's client area. None on failure.
pub fn create_main(hwnd: Hwnd, w: i32, h: i32, force_warp: bool, vsync: bool) -> Option<(WindowId, DeviceInfo)> {
    let mut t = new_target(hwnd, w, h, vsync, false);
    // the device still being made on its thread, lazily: the swap chain is made at the
    // window's first frame (begin), which waits for nothing
    let lazy = {
        let e = early();
        e.started && e.lazy && e.force_warp == force_warp && e.thread.is_some()
    };
    if lazy {
        let id = WINDOWS.with(|ws| {
            let ws = &mut *ws.borrow_mut();
            ws.force_warp = force_warp;
            keep_window(ws, t)
        });
        return Some((id, DeviceInfo::default()));
    }
    let info = BE.with(|b| {
        let b = &mut *b.borrow_mut();
        let info = make_device(b, force_warp)?;
        (make_swap(b, &mut t) && make_rtv(b, &mut t)).then_some(info)
    })?;
    let id = WINDOWS.with(|ws| {
        let ws = &mut *ws.borrow_mut();
        ws.force_warp = force_warp;
        ws.info = info.clone();
        keep_window(ws, t)
    });
    if !init() {
        destroy(id);
        return None;
    }
    // textures asked for while the device was made on its thread: made now (DIL's
    // create_target; ready_be() does it on the lazy path)
    BE.with(|b| make_waiting(&mut b.borrow_mut()));
    Some((id, info))
}

/// Another window on the same device. `transparent`: its pixels' alpha is what the
/// desktop sees through (a popup shaped by what it draws), by a DirectComposition swap
/// chain; the window must have been made with WS_EX_NOREDIRECTIONBITMAP, and begin() then
/// clears to nothing.
pub fn create_secondary(hwnd: Hwnd, w: i32, h: i32, transparent: bool) -> Option<WindowId> {
    let mut t = new_target(hwnd, w, h, false, transparent);
    // the device still being made on the thread: not waited for here -- a Window built by
    // the app's first frame would hold that frame up for it. Its swap chain is made at its
    // first begin().
    if device_pending() {
        return Some(WINDOWS.with(|ws| keep_window(&mut ws.borrow_mut(), t)));
    }
    let ok = BE.with(|b| {
        let b = &mut *b.borrow_mut();
        b.dev.is_some() && make_swap(b, &mut t) && make_rtv(b, &mut t)
    });
    ok.then(|| WINDOWS.with(|ws| keep_window(&mut ws.borrow_mut(), t)))
}

pub fn destroy(id: WindowId) {
    let last = WINDOWS.with(|ws| {
        let ws = &mut *ws.borrow_mut();
        match ws.slots.get_mut(id.0 as usize - 1) {
            Some(slot) if slot.is_some() => {
                // (render()'s target, when it is this window's, goes with it)
                let rtv = slot.as_ref().and_then(|t| t.rtv.clone());
                BE.with(|b| {
                    let b = &mut *b.borrow_mut();
                    if b.screen_rtv.as_ref().zip(rtv.as_ref()).is_some_and(|(a, c)| a.same(c)) {
                        b.screen_rtv = None;
                    }
                });
                *slot = None;
            }
            _ => return false,
        }
        ws.slots.iter().all(|s| s.is_none())
    });
    if last {
        // The whole backend goes with the last window -- through graphics_lost(), not a
        // plain reset: lost() moves the generation on, so a TextureId kept from this
        // device can never pass for one of the next device's, and the atlas and the
        // images know to upload again.
        graphics_lost();
    }
}

fn with_window<R>(id: WindowId, f: impl FnOnce(&mut Backend, &mut WindowTarget, &mut bool) -> R) -> Option<R> {
    WINDOWS.with(|ws| {
        let ws = &mut *ws.borrow_mut();
        let Windows { slots, in_frame, .. } = ws;
        let t = slots.get_mut(id.0 as usize - 1)?.as_mut()?;
        Some(BE.with(|b| f(&mut b.borrow_mut(), t, in_frame)))
    })
}

fn resize_target(b: &Backend, t: &mut WindowTarget, in_frame: bool, w: i32, h: i32) {
    if t.swap.is_none() || w <= 0 || h <= 0 || (w == t.w && h == t.h) {
        return;
    }
    // ResizeBuffers would free the view the frame is drawing into: the next begin() does it
    if in_frame {
        return;
    }
    t.rtv = None;
    let (Some(ctx), Some(swap)) = (b.ctx.as_ref(), t.swap.as_ref()) else {
        return;
    };
    ctx.om_set_render_target(None, None);
    let hr = swap.resize_buffers(w as u32, h as u32, t.swap_flags);
    if hr < 0 {
        // The old size stays recorded, so the next begin() sees a mismatch and tries
        // again; committing the new one here left the window with no view and no path
        // back to one.
        complain("ResizeBuffers", hr);
        make_rtv(b, t); // the swap chain still has its old buffers
        return;
    }
    t.w = w;
    t.h = h;
    t.presented = 0; // new buffers: their pixels are unknown
    make_rtv(b, t);
}

pub fn resize(id: WindowId, w: i32, h: i32) {
    with_window(id, |b, t, in_frame| {
        // (the frame's own view of the old buffers must go too)
        if !*in_frame && b.screen_rtv.as_ref().zip(t.rtv.as_ref()).is_some_and(|(a, c)| a.same(c)) {
            b.screen_rtv = None;
        }
        resize_target(b, t, *in_frame, w, h)
    });
}

/// How old the buffer the next begin() draws into is, in frames: 2 once both buffers have
/// been presented, 0 when its pixels are unknown (new buffers, a resize, a lost device).
pub fn buffer_age(id: WindowId) -> i32 {
    with_window(id, |b, t, _| {
        if t.swap.is_none() || b.lost {
            return 0;
        }
        // a device removed since the last Present: the next begin() makes everything
        // again and clears, so nothing of the old frame is kept
        if b.dev.as_ref().is_none_or(|d| d.removed_reason() < 0) {
            return 0;
        }
        if t.presented >= 2 { 2 } else { 0 }
    })
    .unwrap_or(0)
}

/// The device went away: throw it and every swap chain out, make them again.
fn recover() -> bool {
    rdil_core::log::warning("rdil", "Direct3D 11 device lost; making it again");
    let force_warp = WINDOWS.with(|ws| {
        let ws = &mut *ws.borrow_mut();
        for t in ws.slots.iter_mut().flatten() {
            t.rtv = None;
            t.comp = None;
            t.release_swap();
        }
        ws.force_warp
    });
    // every texture uploaded is gone with the device
    graphics_lost();
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        *b = Backend::new(b.generation + 1);
        let Some(info) = make_device(b, force_warp) else {
            return false;
        };
        let fallback = b.warp && !force_warp;
        let swaps = WINDOWS.with(|ws| {
            let ws = &mut *ws.borrow_mut();
            ws.info = info; // (the adapter may be another one now)
            // made again in software though hardware was wanted: looked for again for a
            // while (begin), since what took it away is most likely passing
            ws.hw_probes_left = if fallback { HW_PROBES } else { 0 };
            ws.hw_probe_at = Some(std::time::Instant::now() + HW_PROBE_EVERY);
            ws.slots.iter_mut().flatten().all(|t| make_swap(b, t) && make_rtv(b, t))
        });
        swaps && init_be(b)
    })
}

/// On the software rasteriser by fallback, and a hardware device could be made again: the
/// device is taken for lost, so the next begin() makes everything again on it.
fn leave_warp_if_possible() {
    const LEVELS: [u32; 3] = [d3d::D3D_FEATURE_LEVEL_11_0, d3d::D3D_FEATURE_LEVEL_10_1, d3d::D3D_FEATURE_LEVEL_10_0];
    let forced = WINDOWS.with(|ws| ws.borrow().force_warp);
    BE.with(|b| {
        let b = &mut *b.borrow_mut();
        if forced || !b.warp || b.dev.is_none() || b.lost {
            return;
        }
        if Device::hardware_available(d3d::D3D11_CREATE_DEVICE_BGRA_SUPPORT, &LEVELS) {
            rdil_core::log::info("rdil", "Direct3D 11: a hardware adapter is back; leaving the software rasteriser");
            b.lost = true;
        }
    });
}

/// The displays changed (WM_DISPLAYCHANGE). A device that fell back to the software
/// rasteriser because no hardware one could be made looks for the hardware again; found,
/// the next begin() makes everything again on it.
pub fn display_changed() {
    if device_pending() || early_untaken() {
        return;
    }
    leave_warp_if_possible();
}

/// Makes the window the target of render() and clears it. False when there is nothing to
/// draw into. `keep`: last frame's pixels stay when the buffer has them (a partial
/// redraw clears its damage itself).
pub fn begin(id: WindowId, w: i32, h: i32, r: f32, g: f32, bl: f32, keep: bool) -> bool {
    WINDOWS.with(|ws| ws.borrow_mut().in_frame = false);
    if w <= 0 || h <= 0 {
        return false;
    }
    // the main window's first frame, its device made on the thread (start_device)
    if device_pending() {
        return false;
    }
    // in software since a recovery found no hardware: is it back?
    let probe = WINDOWS.with(|ws| {
        let ws = &mut *ws.borrow_mut();
        let now = std::time::Instant::now();
        if ws.hw_probes_left > 0 && ws.hw_probe_at.is_some_and(|t| now >= t) {
            ws.hw_probes_left -= 1;
            ws.hw_probe_at = Some(now + HW_PROBE_EVERY);
            true
        } else {
            false
        }
    });
    if probe {
        leave_warp_if_possible();
    }
    if !BE.with(|b| ready_early(&mut b.borrow_mut())) && early().started && EARLY_DONE.load(std::sync::atomic::Ordering::Acquire) && BE.with(|b| b.borrow().dev.is_none()) {
        return false;
    }
    let gone = BE.with(|b| {
        let b = b.borrow();
        b.dev.is_none() || b.lost || b.dev.as_ref().is_some_and(|d| d.removed_reason() < 0)
    });
    if gone && !recover() {
        return false;
    }
    with_window(id, |b, t, in_frame| {
        if !ready_be(b) {
            return false;
        }
        // no swap chain: recover() could not make this window's again. Tried again here,
        // not left for good.
        if t.swap.is_none() && !(make_swap(b, t) && make_rtv(b, t)) {
            return false;
        }
        if t.w != w || t.h != h {
            b.screen_rtv = None;
            resize_target(b, t, false, w, h);
        }
        if t.rtv.is_none() {
            make_rtv(b, t); // failed last frame (resize, or recover): another try
        }
        let (Some(rtv), Some(ctx)) = (t.rtv.clone(), b.ctx.clone()) else {
            return false;
        };
        b.screen_w = w;
        b.screen_h = h;
        ctx.om_set_render_target(Some(&rtv), None);
        ctx.rs_set_viewport(w as f32, h as f32);
        full_scissor(&ctx, w, h);
        if keep && t.presented >= 2 {
            // last frame's pixels stay; the damage is cleared as it is drawn
        } else if t.transparent {
            ctx.clear_render_target_view(&rtv, [0.0; 4]);
        } else {
            ctx.clear_render_target_view(&rtv, [r, g, bl, 1.0]);
        }
        b.screen_rtv = Some(rtv);
        *in_frame = true;
        true
    })
    .unwrap_or(false)
}

/// Shows the frame. False when the device was lost (begin() makes it again). `dirty`,
/// when given, is the part of the frame that changed: DWM composes no more than that.
pub fn present(id: WindowId, dirty: Option<&ClipRect>) -> bool {
    present_sync(id, dirty, None)
}

/// As [`present`], saying how many refreshes the frame is shown for at least: 1 waits for
/// the display, 2 to 4 keep the frame up that many refreshes (a host whose frames cannot
/// keep up shows each for two, evenly: rdil_core::pacing::FrameDivisor), 0 does not wait.
/// None is the window's own way (the main window waits, the others do not -- the main
/// one's frame paces the loop). The host asks it of another window in a frame the main one
/// did not present.
pub fn present_sync(id: WindowId, dirty: Option<&ClipRect>, sync: Option<u32>) -> bool {
    with_window(id, |b, t, in_frame| {
        *in_frame = false;
        let Some(swap) = t.swap.as_ref() else {
            return false;
        };
        // (DXGI holds a frame for four refreshes at most)
        let sync = sync.map_or(u32::from(t.vsync), |n| n.min(4));
        // The frames this window may still put in flight, counted before the present.
        // Every present takes one "the display can take a frame" off the handle -- the one
        // a wait took (frame_token) or, for a frame nobody waited for (the token was an
        // earlier frame's, or the host did not wait), one taken here if there is one. What
        // is left on the handle past what the chain allows is taken off too: after a pause
        // the handle holds as many as the chain allows *and* a token may be held over, and
        // with nothing counting them a pause in an animation was followed by four or five
        // frames inside two milliseconds, each a refresh's worth of nothing (DIL: an app's
        // elastic scroll, 2026-12-22). One frame more than was waited for is the most that
        // follows now: the one that puts the loop a frame ahead again.
        if let Some(fw) = t.frame_wait.as_ref() {
            let mut have = u32::from(t.frame_token);
            while have < t.frame_latency + 1 && fw.take_now() {
                have += 1;
            }
            // (one is this present's; of the rest, one may stand for the next frame)
            t.frame_token = have >= 2 && t.frame_latency >= 2;
        }
        // (nothing left of the part inside the target: the whole frame, then)
        let part = dirty.filter(|d| !d.empty() && t.presented >= 2).map(|d| Rect { left: f2i(d.x0.floor()).max(0), top: f2i(d.y0.floor()).max(0), right: f2i(d.x1.ceil()).min(t.w), bottom: f2i(d.y1.ceil()).min(t.h) });
        let hr = match part {
            Some(r) if r.right > r.left && r.bottom > r.top => swap.present_dirty(sync, r),
            _ => swap.present(sync),
        };
        let status = hr as u32;
        if hr >= 0 && status != d3d::DXGI_STATUS_OCCLUDED {
            t.presented += 1;
        }
        // Nothing takes this window's frames (the screen locked, the display off): the
        // present came straight back, having waited for nothing and shown nothing. Which
        // buffer holds what is no longer known, so the next frames are drawn whole; and
        // the host is told (occluded()), to hold its frames itself -- with an animation
        // running the loop otherwise built and presented without a pause, a core for as
        // long as the screen was locked.
        t.occluded = status == d3d::DXGI_STATUS_OCCLUDED;
        if t.occluded {
            t.presented = 0;
        }
        // (a present that failed showed nothing: no frame of the next is spoken for)
        if hr < 0 || t.occluded {
            t.frame_token = false;
        }
        if status == d3d::DXGI_ERROR_DEVICE_REMOVED || status == d3d::DXGI_ERROR_DEVICE_RESET {
            b.lost = true;
            return false;
        }
        if hr < 0 && status != d3d::DXGI_STATUS_OCCLUDED {
            complain("Present", hr);
            return false;
        }
        true
    })
    .unwrap_or(false)
}

/// The frame just drawn, RGB top row first. Between render() and present() only: after
/// present() the back buffer is the other one of the rotation.
pub fn read(id: WindowId, x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    with_window(id, |b, t, in_frame| {
        let swap = t.swap.as_ref()?;
        if w <= 0 || h <= 0 || x < 0 || y < 0 || x + w > t.w || y + h > t.h {
            return None;
        }
        if !*in_frame {
            rdil_core::log::warning("rdil", "d3d11::read() outside a frame: the presented buffer's pixels are undefined");
        }
        let (dev, ctx) = (b.dev.as_ref()?, b.ctx.as_ref()?);
        let back = swap.back_buffer().ok()?;
        let mut d = back.desc();
        d.usage = d3d::D3D11_USAGE_STAGING;
        d.bind_flags = 0;
        d.cpu_access_flags = d3d::D3D11_CPU_ACCESS_READ;
        d.misc_flags = 0;
        let stage = dev.create_texture2d(&d, None).ok()?;
        ctx.copy_resource(&stage, &back);
        let (xu, yu, wu, hu) = (x as usize, y as usize, w as usize, h as usize);
        let mut rgb = vec![0u8; wu * hu * 3];
        let ok = ctx.read_rows(&stage, |row, src| {
            if row < yu || row >= yu + hu || src.len() < (xu + wu) * 4 {
                return;
            }
            let dst = &mut rgb[(row - yu) * wu * 3..(row - yu + 1) * wu * 3];
            for col in 0..wu {
                // BGRA -> RGB
                dst[col * 3] = src[(xu + col) * 4 + 2];
                dst[col * 3 + 1] = src[(xu + col) * 4 + 1];
                dst[col * 3 + 2] = src[(xu + col) * 4];
            }
        });
        ok.then_some(rgb)
    })
    .flatten()
}

/// What a driver reset does to the app: the next begin() makes everything again.
pub fn simulate_loss() {
    BE.with(|b| b.borrow_mut().lost = true);
}

/// The main window's "the display can take a frame" handle, to wait on before a frame is
/// built instead of waiting inside present() (`rdil_sys::win::wait_messages_first`). None
/// when the swap chain has none (an old system, DIL_NO_WAITABLE=1, another window's) or
/// when a wait already came through and no frame was presented since. A wait that comes
/// through is told with [`frame_waited`]: it took the one frame the chain allows, and a
/// second wait before a present() would never end.
pub fn frame_wait_handle(id: WindowId) -> Option<isize> {
    with_window(id, |_, t, _| if t.swap.is_some() && !t.frame_token { t.frame_wait.as_ref().map(|f| f.raw()) } else { None }).flatten()
}

/// Whether the last present showed nothing because nothing takes this window's frames --
/// the screen is locked, the display is off. That present did not wait for the display
/// either, so a host that goes on asking for frames holds them itself meanwhile; the
/// frames after it are drawn whole.
pub fn occluded(id: WindowId) -> bool {
    with_window(id, |_, t, _| t.occluded).unwrap_or(false)
}

pub fn frame_waited(id: WindowId) {
    with_window(id, |_, t, _| {
        if t.frame_wait.is_some() {
            t.frame_token = true;
        }
    });
}

/// A ShaderEffect's Direct3D 11 bytecode, under the GLSL text it stands for: generated
/// code of an app that has one registers it before the first frame. Once is enough.
pub fn register_shader(glsl_source: &str, bytecode: &'static [u8]) {
    REGISTRY.with(|r| {
        let r = &mut *r.borrow_mut();
        if !r.iter().any(|e| e.0 == glsl_source) {
            r.push((glsl_source.to_string(), bytecode));
        }
    });
}
