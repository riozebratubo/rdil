//! Metal behind a checked layer (DECISIONS.md D23), for rdil's Metal backend (DIL's
//! dil_metal.mm). The calls are Objective-C messages sent from Rust (`objc_msgSend`), with
//! no Objective-C source; [`Gpu`] owns every Metal object, hands out typed ids, and is the
//! only code that messages them.
//!
//! **Unverified.** This was written without a Mac (D23): it is type-checked for Apple
//! targets and nothing more. Every selector, constant, struct passed by value and
//! ownership rule here is from the Metal headers as remembered, and is first built, run
//! and compared with DIL's on the Mac (R12). Until then treat a wrong selector as likely.
//!
//! What makes the surface safe (once the above holds):
//!
//! - Ids, not objects: a stale or foreign id is refused. Nothing Objective-C leaves here.
//! - Ownership is counted here: what a `new...` or `alloc` returns is released when its
//!   id is freed; what is autoreleased (command buffers, encoders, drawables) is retained
//!   for as long as this module holds it, and every public call runs inside an autorelease
//!   pool. A command buffer in flight retains what it uses, so freeing is immediate, as
//!   ARC's is in DIL.
//! - Memory is never lent: a buffer's contents are written and read by bounds-checked
//!   copies.
//! - An encoder is given only what fits: the scissor inside the pass's target, buffer
//!   offsets inside their buffers, an indexed draw inside the index buffer, copies inside
//!   both textures. (An index past the vertex buffer reads what Metal defines: zeros.)
//!
//! Not here yet, owed to the Mac: the device observer and the command buffers' completion
//! handlers (Objective-C blocks). A device that went away is found by asking the command
//! buffers waited for ([`Gpu::device_gone`]) rather than told by a handler.

// Every block below is an Objective-C message (or a C call of the runtime or of Metal) to
// an object this module made and still holds, with the argument types of the method it
// names: the argument above, once, rather than at each of some two hundred sends.
// (a message whose receiver or argument is itself a message nests one block in another)
#![allow(unused_unsafe, clippy::undocumented_unsafe_blocks, clippy::too_many_arguments, clippy::missing_transmute_annotations)]

use core::ffi::{CStr, c_char, c_void};
use core::ptr::null_mut;

type Id = *mut c_void;
type Sel = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn objc_msgSend();
    fn objc_retain(obj: Id) -> Id;
    fn objc_release(obj: Id);
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "Metal", kind = "framework")]
unsafe extern "C" {
    fn MTLCreateSystemDefaultDevice() -> Id;
    #[cfg(target_os = "macos")]
    fn MTLCopyAllDevices() -> Id;
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}

/// A selector, looked up once at each place it is named.
macro_rules! sel {
    ($name:literal) => {
        $crate::apple_sel!($name)
    };
}

/// `[obj selector: arg ...]`, each argument with the C type the method takes it as.
macro_rules! msg {
    ($ret:ty; $obj:expr, $name:literal $(, $arg:expr => $ty:ty)* $(,)?) => {{
        let f: unsafe extern "C" fn(Id, Sel $(, $ty)*) -> $ret = unsafe { core::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        let s = sel!($name);
        unsafe { f($obj, s $(, $arg)*) }
    }};
}

// A VideoToolbox picture drawn into a target (D92 stage 4): Gpu::draw_pixel_buffer.
#[path = "metal_video.rs"]
mod video;
pub use video::PARAMS_BYTES as VIDEO_PARAMS_BYTES;

fn class(name: &CStr) -> Id {
    unsafe { objc_getClass(name.as_ptr()) }
}

/// `[[Class alloc] init]`: owned.
fn new_object(name: &CStr) -> Id {
    let a = msg!(Id; class(name), "alloc");
    msg!(Id; a, "init")
}

fn retain(o: Id) -> Id {
    if o.is_null() { o } else { unsafe { objc_retain(o) } }
}

fn release(o: Id) {
    if !o.is_null() {
        unsafe { objc_release(o) };
    }
}

/// An NSString of `s`, autoreleased.
fn ns_string(s: &str) -> Id {
    let mut z = Vec::with_capacity(s.len() + 1);
    z.extend(s.bytes().filter(|&b| b != 0));
    z.push(0);
    msg!(Id; class(c"NSString"), "stringWithUTF8String:", z.as_ptr().cast() => *const c_char)
}

fn string_of(ns: Id) -> String {
    if ns.is_null() {
        return String::new();
    }
    let p = msg!(*const c_char; ns, "UTF8String");
    if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

/// An autorelease pool for the length of a call.
struct Pool(*mut c_void);

impl Pool {
    fn new() -> Pool {
        Pool(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

// ---- Metal's numbers ----

const MTL_TEXTURE_TYPE_2D: usize = 2;
const MTL_STORAGE_MODE_PRIVATE: usize = 2;
/// MTLResourceStorageModeShared (0) | MTLResourceCPUCacheModeWriteCombined (1)
const MTL_RESOURCE_SHARED_WRITE_COMBINED: usize = 1;
const MTL_RESOURCE_SHARED: usize = 0;
const MTL_PIXEL_FORMAT_R8_UNORM: usize = 10;
const MTL_PIXEL_FORMAT_RGBA8_UNORM: usize = 70;
const MTL_PIXEL_FORMAT_BGRA8_UNORM: usize = 80;
const MTL_PIXEL_FORMAT_STENCIL8: usize = 253;
const MTL_TEXTURE_USAGE_SHADER_READ: usize = 1;
const MTL_TEXTURE_USAGE_RENDER_TARGET: usize = 4;
const MTL_TEXTURE_SWIZZLE_RED: u8 = 2;
const MTL_LANGUAGE_VERSION_2_1: usize = (2 << 16) + 1;
const MTL_VERTEX_FORMAT_UCHAR4_NORMALIZED: usize = 9;
const MTL_VERTEX_FORMAT_FLOAT2: usize = 29;
const MTL_VERTEX_STEP_FUNCTION_PER_VERTEX: usize = 1;
const MTL_LOAD_ACTION_LOAD: usize = 1;
const MTL_LOAD_ACTION_CLEAR: usize = 2;
const MTL_STORE_ACTION_DONT_CARE: usize = 0;
const MTL_STORE_ACTION_STORE: usize = 1;
const MTL_PRIMITIVE_TYPE_TRIANGLE: usize = 3;
const MTL_INDEX_TYPE_UINT32: usize = 1;
const MTL_COMMAND_BUFFER_STATUS_COMPLETED: usize = 4;
const MTL_COMMAND_BUFFER_STATUS_ERROR: usize = 5;
const MTL_COMMAND_BUFFER_ERROR_ACCESS_REVOKED: isize = 4;
const MTL_COMMAND_BUFFER_ERROR_DEVICE_REMOVED: isize = 11;
const MTL_GPU_FAMILY_APPLE1: isize = 1001;
const MTL_GPU_FAMILY_MAC2: isize = 2002;
const MTL_COMPARE_ALWAYS: usize = 7;

#[repr(C)]
#[derive(Clone, Copy)]
struct MtlOrigin {
    x: usize,
    y: usize,
    z: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MtlSize {
    w: usize,
    h: usize,
    d: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MtlScissorRect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MtlViewport {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    near: f64,
    far: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MtlClearColor {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MtlSwizzle {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CgSize {
    w: f64,
    h: f64,
}

// ---- ids ----

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub struct $name { index: u32, generation: u32 }
        impl From<(u32, u32)> for $name {
            fn from(v: (u32, u32)) -> $name { $name { index: v.0, generation: v.1 } }
        }
        impl From<$name> for (u32, u32) {
            fn from(v: $name) -> (u32, u32) { (v.index, v.generation) }
        }
    )*};
}

ids! {
    /// A shared (CPU-visible) buffer.
    BufId,
    /// A texture.
    TexId,
    /// A compiled shader function.
    FuncId,
    /// A render pipeline state.
    PipeId,
    /// A depth-stencil state.
    StencilId,
}

struct Arena<T> {
    slots: Vec<(u32, Option<T>)>,
    free: Vec<u32>,
}

impl<T> Arena<T> {
    fn new() -> Arena<T> {
        Arena { slots: Vec::new(), free: Vec::new() }
    }
    fn put<I: From<(u32, u32)>>(&mut self, v: T) -> I {
        if let Some(i) = self.free.pop() {
            let s = &mut self.slots[i as usize];
            s.1 = Some(v);
            return I::from((i, s.0));
        }
        self.slots.push((1, Some(v)));
        I::from((self.slots.len() as u32 - 1, 1))
    }
    fn get<I: Into<(u32, u32)>>(&self, id: I) -> Option<&T> {
        let (i, g) = id.into();
        self.slots.get(i as usize).filter(|s| s.0 == g).and_then(|s| s.1.as_ref())
    }
    fn take<I: Into<(u32, u32)>>(&mut self, id: I) -> Option<T> {
        let (i, g) = id.into();
        let s = self.slots.get_mut(i as usize).filter(|s| s.0 == g)?;
        let v = s.1.take()?;
        s.0 = s.0.wrapping_add(1).max(1);
        self.free.push(i);
        Some(v)
    }
    fn drain(&mut self) -> Vec<T> {
        self.free.clear();
        self.slots.drain(..).filter_map(|s| s.1).collect()
    }
}

struct Buf {
    obj: Id,
    len: usize,
}

struct Tex {
    obj: Id,
    w: i32,
    h: i32,
    levels: u32,
    format: usize,
    render_target: bool,
}

struct Pipe {
    obj: Id,
    stencil: bool,
}

/// What a texture is for: its format, usage and levels follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexUse {
    /// a picture: RGBA8, sampled
    Texture,
    /// one channel read as (r, r, r, r) by the texture's own swizzle (only where
    /// [`Gpu::swizzle`] says the GPU has one)
    TextureR8,
    /// a picture with a mip chain
    TextureMips,
    /// a layer, a headless frame, the retained frame: drawn into and sampled (BGRA8)
    Target,
    /// a layer's copy with a mip chain
    TargetMips,
    /// the copy a blend mode reads: sampled (BGRA8)
    Backdrop,
    /// a layer's stencil
    Stencil,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Smp {
    Linear,
    Nearest,
    Mipmap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Factor {
    Zero,
    One,
    SrcAlpha,
    OneMinusSrcAlpha,
    DstAlpha,
    OneMinusDstAlpha,
    DstColor,
    OneMinusSrcColor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StencilOp {
    Keep,
    Zero,
    Invert,
    IncrementWrap,
    DecrementWrap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    Always,
    Equal,
    NotEqual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StencilFace {
    pub fail: StencilOp,
    pub pass: StencilOp,
    pub compare: Compare,
    pub read_mask: u32,
    pub write_mask: u32,
}

/// A pipeline: its two functions, how it blends, and whether it is for a pass with a
/// stencil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipeDesc {
    pub vert: FuncId,
    pub frag: FuncId,
    pub blend: bool,
    pub src_color: Factor,
    pub dst_color: Factor,
    pub src_alpha: Factor,
    pub dst_alpha: Factor,
    pub color_max: bool,
    pub write_color: bool,
    pub stencil: bool,
}

/// The host's CAMetalLayer, as a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer(pub usize);

#[derive(Clone, Copy)]
struct OpenPass {
    w: i32,
    h: i32,
    stencil: bool,
}

/// How many levels a full mip chain of w x h has.
pub fn mip_levels(w: i32, h: i32) -> u32 {
    let (mut n, mut m) = (1, w.max(h));
    while m > 1 {
        m >>= 1;
        n += 1;
    }
    n
}

const SLOTS: usize = 3;

/// A device, its queue, and everything made on it.
pub struct Gpu {
    dev: Id,
    q: Id,
    vdesc: Id,
    samplers: [Id; 3],
    swizzle: bool,

    /// the command buffer being recorded, its render encoder and what that draws into
    cb: Id,
    enc: Id,
    pass: Option<OpenPass>,
    /// pending uploads: one command buffer of blits, committed before the next frame's
    up_cb: Id,
    up_blit: Id,
    /// the last one committed: waiting for it waits for the queue
    last_cb: Id,
    /// the last command buffer committed with each slot
    slot_last: [Id; SLOTS],
    slot: usize,
    drawable: Id,
    drawable_tex: Option<TexId>,
    gone: bool,

    bufs: Arena<Buf>,
    texs: Arena<Tex>,
    funcs: Arena<Id>,
    pipes: Arena<Pipe>,
    stencils: Arena<Id>,
    failure: Option<String>,
    /// the video draws' pipeline, texture cache and what is in flight
    video: video::State,
}

impl Gpu {
    /// The device and its queue. `layer`'s device first when it has one, else the one
    /// `want_device` names (DIL_METAL_DEVICE: a substring of its name), else the system's
    /// default, else any. None on a machine with no Metal device.
    ///
    /// # Safety
    /// `layer`, when given, is a live CAMetalLayer.
    pub unsafe fn new(want_device: Option<&str>, layer: Option<Layer>) -> Option<Gpu> {
        let _pool = Pool::new();
        let dev = Gpu::pick_device(want_device, layer);
        if dev.is_null() {
            return None;
        }
        let dev = retain(dev);
        let q = msg!(Id; dev, "newCommandQueue");
        if q.is_null() {
            release(dev);
            return None;
        }
        // R8 read as (r, r, r, r) by the texture itself where the GPU can
        let swizzle = msg!(u8; dev, "supportsFamily:", MTL_GPU_FAMILY_MAC2 => isize) != 0 || msg!(u8; dev, "supportsFamily:", MTL_GPU_FAMILY_APPLE1 => isize) != 0;

        // the one vertex: pos (float2), uv (float2), col (RGBA8, byte 0 red), from buffer 0
        let vdesc = new_object(c"MTLVertexDescriptor");
        let attrs = msg!(Id; vdesc, "attributes");
        for (i, (format, offset)) in [(MTL_VERTEX_FORMAT_FLOAT2, 0usize), (MTL_VERTEX_FORMAT_FLOAT2, 8), (MTL_VERTEX_FORMAT_UCHAR4_NORMALIZED, 16)].into_iter().enumerate() {
            let a = msg!(Id; attrs, "objectAtIndexedSubscript:", i => usize);
            msg!((); a, "setFormat:", format => usize);
            msg!((); a, "setOffset:", offset => usize);
            msg!((); a, "setBufferIndex:", 0 => usize);
        }
        let l0 = msg!(Id; msg!(Id; vdesc, "layouts"), "objectAtIndexedSubscript:", 0 => usize);
        msg!((); l0, "setStride:", 20 => usize);
        msg!((); l0, "setStepFunction:", MTL_VERTEX_STEP_FUNCTION_PER_VERTEX => usize);
        msg!((); l0, "setStepRate:", 1 => usize);

        let mut g = Gpu {
            dev,
            q,
            vdesc,
            samplers: [null_mut(); 3],
            swizzle,
            cb: null_mut(),
            enc: null_mut(),
            pass: None,
            up_cb: null_mut(),
            up_blit: null_mut(),
            last_cb: null_mut(),
            slot_last: [null_mut(); SLOTS],
            slot: 0,
            drawable: null_mut(),
            drawable_tex: None,
            gone: false,
            bufs: Arena::new(),
            texs: Arena::new(),
            funcs: Arena::new(),
            pipes: Arena::new(),
            stencils: Arena::new(),
            failure: None,
            video: video::State::default(),
        };
        g.make_sampler(Smp::Linear).then_some(g)
    }

    fn pick_device(want: Option<&str>, layer: Option<Layer>) -> Id {
        if let Some(l) = layer.filter(|l| l.0 != 0) {
            let d = msg!(Id; l.0 as Id, "device");
            if !d.is_null() {
                return d;
            }
        }
        #[cfg(target_os = "macos")]
        {
            // (owned by the copy; the pool the caller holds lets it go)
            let all = msg!(Id; unsafe { MTLCopyAllDevices() }, "autorelease");
            let n = if all.is_null() { 0 } else { msg!(usize; all, "count") };
            if let Some(want) = want.filter(|w| !w.is_empty()) {
                for i in 0..n {
                    let d = msg!(Id; all, "objectAtIndex:", i => usize);
                    if string_of(msg!(Id; d, "name")).contains(want) {
                        return d;
                    }
                }
            }
            let d = msg!(Id; unsafe { MTLCreateSystemDefaultDevice() }, "autorelease");
            if !d.is_null() {
                return d;
            }
            if n > 0 { msg!(Id; all, "objectAtIndex:", 0usize => usize) } else { null_mut() }
        }
        #[cfg(not(target_os = "macos"))]
        {
            // an iPhone or iPad has the one GPU
            let _ = want;
            msg!(Id; unsafe { MTLCreateSystemDefaultDevice() }, "autorelease")
        }
    }

    /// What was refused last, once: what to log.
    pub fn take_failure(&mut self) -> Option<String> {
        self.failure.take()
    }

    fn fail(&mut self, what: &str) {
        self.failure = Some(what.to_string());
    }

    pub fn device_name(&self) -> String {
        let _pool = Pool::new();
        string_of(msg!(Id; self.dev, "name"))
    }

    /// "integrated", "external" or "discrete" (a Mac's); "Apple GPU" elsewhere.
    pub fn device_kind(&self) -> &'static str {
        #[cfg(target_os = "macos")]
        {
            if msg!(u8; self.dev, "isLowPower") != 0 {
                "integrated"
            } else if msg!(u8; self.dev, "isRemovable") != 0 {
                "external"
            } else {
                "discrete"
            }
        }
        #[cfg(not(target_os = "macos"))]
        "Apple GPU"
    }

    /// Whether a one-channel texture is read as (r, r, r, r) by the texture itself.
    pub fn swizzle(&self) -> bool {
        self.swizzle
    }

    /// Whether a command buffer waited for reported the device removed (or, on iOS, its
    /// access revoked).
    pub fn device_gone(&self) -> bool {
        self.gone
    }

    /// Which of the command buffers in flight is being (or was last) recorded.
    pub fn slot(&self) -> usize {
        self.slot
    }

    fn note_status(&mut self, cb: Id) -> bool {
        let status = msg!(usize; cb, "status");
        if status == MTL_COMMAND_BUFFER_STATUS_ERROR {
            let err = msg!(Id; cb, "error");
            let code = if err.is_null() { 0 } else { msg!(isize; err, "code") };
            if code == MTL_COMMAND_BUFFER_ERROR_DEVICE_REMOVED || code == MTL_COMMAND_BUFFER_ERROR_ACCESS_REVOKED {
                self.gone = true;
            }
            self.failure = Some(format!("a command buffer failed ({code}): {}", if err.is_null() { String::new() } else { string_of(msg!(Id; err, "localizedDescription")) }));
        }
        status == MTL_COMMAND_BUFFER_STATUS_COMPLETED
    }

    // ---- buffers ----

    /// A shared buffer of `len` bytes; `write_combined` for one only ever written.
    pub fn create_buffer(&mut self, len: usize, write_combined: bool) -> Option<BufId> {
        if len == 0 {
            return None;
        }
        let _pool = Pool::new();
        let obj = msg!(Id; self.dev, "newBufferWithLength:options:", len => usize, if write_combined { MTL_RESOURCE_SHARED_WRITE_COMBINED } else { MTL_RESOURCE_SHARED } => usize);
        if obj.is_null() {
            self.fail("newBufferWithLength");
            return None;
        }
        Some(self.bufs.put(Buf { obj, len }))
    }

    pub fn buffer_len(&self, id: BufId) -> usize {
        self.bufs.get(id).map_or(0, |b| b.len)
    }

    fn contents(b: &Buf) -> *mut u8 {
        msg!(*mut c_void; b.obj, "contents").cast()
    }

    /// Copies `data` into the buffer at `offset`. False, and nothing written, when it does
    /// not fit.
    pub fn write_buffer(&mut self, id: BufId, offset: usize, data: &[u8]) -> bool {
        let Some(b) = self.bufs.get(id) else { return false };
        let p = Gpu::contents(b);
        if p.is_null() || offset.checked_add(data.len()).is_none_or(|e| e > b.len) {
            return false;
        }
        // (the contents are `len` bytes, live while the buffer is; the range was checked)
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), p.add(offset), data.len()) };
        true
    }

    /// Copies the buffer's first bytes out into `out`.
    pub fn read_buffer(&self, id: BufId, out: &mut [u8]) -> bool {
        let Some(b) = self.bufs.get(id) else { return false };
        let p = Gpu::contents(b);
        if p.is_null() || out.len() > b.len {
            return false;
        }
        unsafe { core::ptr::copy_nonoverlapping(p, out.as_mut_ptr(), out.len()) };
        true
    }

    /// Lets go of a buffer (a command buffer in flight keeps it until it is done).
    pub fn free_buffer(&mut self, id: BufId) {
        if let Some(b) = self.bufs.take(id) {
            release(b.obj);
        }
    }

    // ---- textures ----

    pub fn create_texture(&mut self, w: i32, h: i32, usage: TexUse) -> Option<TexId> {
        if w <= 0 || h <= 0 || (usage == TexUse::TextureR8 && !self.swizzle) {
            return None;
        }
        let _pool = Pool::new();
        let (read, target) = (MTL_TEXTURE_USAGE_SHADER_READ, MTL_TEXTURE_USAGE_RENDER_TARGET);
        let (format, bits, mips) = match usage {
            TexUse::Texture => (MTL_PIXEL_FORMAT_RGBA8_UNORM, read, false),
            TexUse::TextureR8 => (MTL_PIXEL_FORMAT_R8_UNORM, read, false),
            TexUse::TextureMips => (MTL_PIXEL_FORMAT_RGBA8_UNORM, read, true),
            TexUse::Target => (MTL_PIXEL_FORMAT_BGRA8_UNORM, target | read, false),
            TexUse::TargetMips => (MTL_PIXEL_FORMAT_BGRA8_UNORM, target | read, true),
            TexUse::Backdrop => (MTL_PIXEL_FORMAT_BGRA8_UNORM, read, false),
            TexUse::Stencil => (MTL_PIXEL_FORMAT_STENCIL8, target, false),
        };
        let levels = if mips { mip_levels(w, h) } else { 1 };
        let d = new_object(c"MTLTextureDescriptor");
        msg!((); d, "setTextureType:", MTL_TEXTURE_TYPE_2D => usize);
        msg!((); d, "setWidth:", w as usize => usize);
        msg!((); d, "setHeight:", h as usize => usize);
        msg!((); d, "setMipmapLevelCount:", levels as usize => usize);
        msg!((); d, "setStorageMode:", MTL_STORAGE_MODE_PRIVATE => usize); // the GPU's own; pixels come in and out by blits
        msg!((); d, "setPixelFormat:", format => usize);
        msg!((); d, "setUsage:", bits => usize);
        if usage == TexUse::TextureR8 {
            let red = MtlSwizzle { r: MTL_TEXTURE_SWIZZLE_RED, g: MTL_TEXTURE_SWIZZLE_RED, b: MTL_TEXTURE_SWIZZLE_RED, a: MTL_TEXTURE_SWIZZLE_RED };
            msg!((); d, "setSwizzle:", red => MtlSwizzle);
        }
        let obj = msg!(Id; self.dev, "newTextureWithDescriptor:", d => Id);
        release(d);
        if obj.is_null() {
            self.fail("newTextureWithDescriptor");
            return None;
        }
        Some(self.texs.put(Tex { obj, w, h, levels, format, render_target: bits & target != 0 }))
    }

    /// A texture's width, height and mip levels.
    pub fn texture_size(&self, id: TexId) -> Option<(i32, i32, u32)> {
        self.texs.get(id).map(|t| (t.w, t.h, t.levels))
    }

    /// Whether the texture is an RGBA8 picture (what a mip chain can be made of).
    pub fn texture_is_rgba(&self, id: TexId) -> bool {
        self.texs.get(id).is_some_and(|t| t.format == MTL_PIXEL_FORMAT_RGBA8_UNORM)
    }

    pub fn free_texture(&mut self, id: TexId) {
        if Some(id) == self.drawable_tex {
            return; // the drawable's: it goes with the drawable
        }
        if let Some(t) = self.texs.take(id) {
            release(t.obj);
        }
    }

    // ---- shaders, pipelines, states ----

    /// Compiles MSL source (language 2.1, fast math off: GL's and SPIR-V's arithmetic) and
    /// takes its entry point.
    pub fn compile(&mut self, src: &str, entry: &str) -> Option<FuncId> {
        let _pool = Pool::new();
        let o = new_object(c"MTLCompileOptions");
        msg!((); o, "setLanguageVersion:", MTL_LANGUAGE_VERSION_2_1 => usize);
        msg!((); o, "setFastMathEnabled:", 0 => u8);
        let mut err: Id = null_mut();
        let lib = msg!(Id; self.dev, "newLibraryWithSource:options:error:", ns_string(src) => Id, o => Id, &mut err => *mut Id);
        release(o);
        if lib.is_null() {
            self.failure = Some(format!("{entry}: {}", if err.is_null() { "the MSL did not compile".to_string() } else { string_of(msg!(Id; err, "localizedDescription")) }));
            return None;
        }
        let f = msg!(Id; lib, "newFunctionWithName:", ns_string(entry) => Id);
        release(lib);
        if f.is_null() {
            self.failure = Some(format!("{entry}: no such entry point in its library"));
            return None;
        }
        Some(self.funcs.put(f))
    }

    pub fn free_function(&mut self, id: FuncId) {
        if let Some(f) = self.funcs.take(id) {
            release(f);
        }
    }

    pub fn create_pipeline(&mut self, d: &PipeDesc) -> Option<PipeId> {
        let (Some(&vert), Some(&frag)) = (self.funcs.get(d.vert), self.funcs.get(d.frag)) else { return None };
        let _pool = Pool::new();
        let f = |k: Factor| -> usize {
            match k {
                Factor::Zero => 0,
                Factor::One => 1,
                Factor::OneMinusSrcColor => 3,
                Factor::SrcAlpha => 4,
                Factor::OneMinusSrcAlpha => 5,
                Factor::DstColor => 6,
                Factor::DstAlpha => 8,
                Factor::OneMinusDstAlpha => 9,
            }
        };
        let pd = new_object(c"MTLRenderPipelineDescriptor");
        msg!((); pd, "setVertexFunction:", vert => Id);
        msg!((); pd, "setFragmentFunction:", frag => Id);
        msg!((); pd, "setVertexDescriptor:", self.vdesc => Id);
        msg!((); pd, "setRasterSampleCount:", 1 => usize);
        let a = msg!(Id; msg!(Id; pd, "colorAttachments"), "objectAtIndexedSubscript:", 0 => usize);
        msg!((); a, "setPixelFormat:", MTL_PIXEL_FORMAT_BGRA8_UNORM => usize);
        msg!((); a, "setBlendingEnabled:", d.blend as u8 => u8);
        msg!((); a, "setRgbBlendOperation:", if d.color_max { 4 } else { 0 } => usize);
        msg!((); a, "setAlphaBlendOperation:", 0 => usize);
        msg!((); a, "setSourceRGBBlendFactor:", f(d.src_color) => usize);
        msg!((); a, "setDestinationRGBBlendFactor:", f(d.dst_color) => usize);
        msg!((); a, "setSourceAlphaBlendFactor:", f(d.src_alpha) => usize);
        msg!((); a, "setDestinationAlphaBlendFactor:", f(d.dst_alpha) => usize);
        msg!((); a, "setWriteMask:", if d.write_color { 0xF } else { 0 } => usize);
        if d.stencil {
            msg!((); pd, "setStencilAttachmentPixelFormat:", MTL_PIXEL_FORMAT_STENCIL8 => usize);
        }
        let mut err: Id = null_mut();
        let p = msg!(Id; self.dev, "newRenderPipelineStateWithDescriptor:error:", pd => Id, &mut err => *mut Id);
        release(pd);
        if p.is_null() {
            self.failure = Some(format!("newRenderPipelineState: {}", if err.is_null() { "(no detail)".to_string() } else { string_of(msg!(Id; err, "localizedDescription")) }));
            return None;
        }
        Some(self.pipes.put(Pipe { obj: p, stencil: d.stencil }))
    }

    pub fn free_pipeline(&mut self, id: PipeId) {
        if let Some(p) = self.pipes.take(id) {
            release(p.obj);
        }
    }

    /// A depth-stencil state that never tests depth; `faces`: the front's and the back's
    /// stencil, None for no stencil test.
    pub fn create_stencil_state(&mut self, faces: Option<(StencilFace, StencilFace)>) -> Option<StencilId> {
        let _pool = Pool::new();
        let d = new_object(c"MTLDepthStencilDescriptor");
        msg!((); d, "setDepthCompareFunction:", MTL_COMPARE_ALWAYS => usize);
        msg!((); d, "setDepthWriteEnabled:", 0 => u8);
        if let Some((front, back)) = faces {
            for (face, setter_front) in [(front, true), (back, false)] {
                let op = |o: StencilOp| -> usize {
                    match o {
                        StencilOp::Keep => 0,
                        StencilOp::Zero => 1,
                        StencilOp::Invert => 5,
                        StencilOp::IncrementWrap => 6,
                        StencilOp::DecrementWrap => 7,
                    }
                };
                let cmp: usize = match face.compare {
                    Compare::Always => MTL_COMPARE_ALWAYS,
                    Compare::Equal => 2,
                    Compare::NotEqual => 5,
                };
                let s = new_object(c"MTLStencilDescriptor");
                msg!((); s, "setStencilCompareFunction:", cmp => usize);
                msg!((); s, "setStencilFailureOperation:", op(face.fail) => usize);
                msg!((); s, "setDepthFailureOperation:", 0 => usize);
                msg!((); s, "setDepthStencilPassOperation:", op(face.pass) => usize);
                msg!((); s, "setReadMask:", face.read_mask => u32);
                msg!((); s, "setWriteMask:", face.write_mask => u32);
                if setter_front {
                    msg!((); d, "setFrontFaceStencil:", s => Id);
                } else {
                    msg!((); d, "setBackFaceStencil:", s => Id);
                }
                release(s);
            }
        }
        let st = msg!(Id; self.dev, "newDepthStencilStateWithDescriptor:", d => Id);
        release(d);
        if st.is_null() { None } else { Some(self.stencils.put(st)) }
    }

    fn make_sampler(&mut self, s: Smp) -> bool {
        if !self.samplers[s as usize].is_null() {
            return true;
        }
        let (filter, mip): (usize, usize) = match s {
            Smp::Linear => (1, 0),
            Smp::Nearest => (0, 0),
            Smp::Mipmap => (1, 2),
        };
        let sd = new_object(c"MTLSamplerDescriptor");
        msg!((); sd, "setMinFilter:", filter => usize);
        msg!((); sd, "setMagFilter:", filter => usize);
        msg!((); sd, "setMipFilter:", mip => usize);
        msg!((); sd, "setSAddressMode:", 0 => usize); // clamp to edge
        msg!((); sd, "setTAddressMode:", 0 => usize);
        msg!((); sd, "setRAddressMode:", 0 => usize);
        msg!((); sd, "setNormalizedCoordinates:", 1 => u8);
        self.samplers[s as usize] = msg!(Id; self.dev, "newSamplerStateWithDescriptor:", sd => Id);
        release(sd);
        !self.samplers[s as usize].is_null()
    }

    // ---- command buffers ----

    fn new_command_buffer(&mut self) -> Id {
        // (autoreleased: kept for as long as this holds it; it retains what it uses)
        retain(msg!(Id; self.q, "commandBuffer"))
    }

    fn set_last(&mut self, cb: Id) {
        release(self.last_cb);
        self.last_cb = retain(cb);
    }

    /// Commits the pending uploads, so that whatever is committed after them sees their pixels.
    pub fn flush_uploads(&mut self) {
        if self.up_cb.is_null() {
            return;
        }
        let _pool = Pool::new();
        msg!((); self.up_blit, "endEncoding");
        msg!((); self.up_cb, "commit");
        let cb = self.up_cb;
        self.set_last(cb);
        release(self.up_blit);
        release(self.up_cb);
        self.up_blit = null_mut();
        self.up_cb = null_mut();
    }

    /// Waits for everything committed so far (one queue runs its command buffers in order).
    pub fn wait_idle(&mut self) {
        self.flush_uploads();
        let _pool = Pool::new();
        if !self.last_cb.is_null() {
            msg!((); self.last_cb, "waitUntilCompleted");
            let cb = self.last_cb;
            self.note_status(cb);
            release(cb);
            self.last_cb = null_mut();
        }
        for s in &mut self.slot_last {
            release(*s);
            *s = null_mut();
        }
    }

    /// Opens the command buffer of a frame or a read-back: the next slot, once the GPU is
    /// done with what it last recorded there.
    pub fn begin_recording(&mut self) -> bool {
        let _pool = Pool::new();
        self.slot = (self.slot + 1) % SLOTS;
        let last = self.slot_last[self.slot];
        if !last.is_null() {
            msg!((); last, "waitUntilCompleted");
            self.note_status(last);
            release(last);
            self.slot_last[self.slot] = null_mut();
        }
        release(self.cb);
        self.cb = self.new_command_buffer();
        !self.cb.is_null()
    }

    pub fn recording(&self) -> bool {
        !self.cb.is_null()
    }

    /// Drops the recording without committing it: nothing of it runs.
    pub fn abandon_recording(&mut self) {
        self.end_pass();
        release(self.cb);
        self.cb = null_mut();
        self.drop_drawable();
    }

    fn commit_now(&mut self) -> Id {
        self.end_pass();
        self.flush_uploads();
        msg!((); self.cb, "commit");
        let cb = self.cb;
        release(self.slot_last[self.slot]);
        self.slot_last[self.slot] = retain(cb);
        self.set_last(cb);
        self.cb = null_mut();
        cb // (still owned: the caller releases it)
    }

    /// Commits the recording (after the uploads it may sample).
    pub fn commit(&mut self) {
        if self.cb.is_null() {
            return;
        }
        let _pool = Pool::new();
        let cb = self.commit_now();
        release(cb);
    }

    /// Commits the recording and waits for it. True when it completed.
    pub fn commit_and_wait(&mut self) -> bool {
        if self.cb.is_null() {
            return false;
        }
        let _pool = Pool::new();
        let cb = self.commit_now();
        msg!((); cb, "waitUntilCompleted");
        let ok = self.note_status(cb);
        release(cb);
        ok
    }

    // ---- uploads (the pending blits) ----

    fn up_blit(&mut self) -> Id {
        if self.up_cb.is_null() {
            self.up_cb = self.new_command_buffer();
            self.up_blit = if self.up_cb.is_null() { null_mut() } else { retain(msg!(Id; self.up_cb, "blitCommandEncoder")) };
            if self.up_blit.is_null() {
                release(self.up_cb);
                self.up_cb = null_mut();
            }
        }
        self.up_blit
    }

    /// Queues pixels staged in `stage` (rows `row` bytes apart) for a rectangle of `tex`.
    pub fn upload(&mut self, stage: BufId, row: usize, tex: TexId, x: i32, y: i32, w: i32, h: i32) -> bool {
        let (Some(s), Some(t)) = (self.bufs.get(stage), self.texs.get(tex)) else { return false };
        let bpp = if t.format == MTL_PIXEL_FORMAT_R8_UNORM { 1 } else { 4 };
        let inside = x >= 0 && y >= 0 && w > 0 && h > 0 && x.checked_add(w).is_some_and(|e| e <= t.w) && y.checked_add(h).is_some_and(|e| e <= t.h);
        if !inside || row < w as usize * bpp || row.checked_mul(h as usize).is_none_or(|n| n > s.len) {
            return false;
        }
        let (sobj, tobj) = (s.obj, t.obj);
        let _pool = Pool::new();
        let blit = self.up_blit();
        if blit.is_null() {
            return false;
        }
        msg!((); blit, "copyFromBuffer:sourceOffset:sourceBytesPerRow:sourceBytesPerImage:sourceSize:toTexture:destinationSlice:destinationLevel:destinationOrigin:",
            sobj => Id, 0 => usize, row => usize, row * h as usize => usize, MtlSize { w: w as usize, h: h as usize, d: 1 } => MtlSize, tobj => Id, 0 => usize, 0 => usize,
            MtlOrigin { x: x as usize, y: y as usize, z: 0 } => MtlOrigin);
        true
    }

    fn copy_and_mips(blit: Id, from: &Tex, to: &Tex) {
        msg!((); blit, "copyFromTexture:sourceSlice:sourceLevel:sourceOrigin:sourceSize:toTexture:destinationSlice:destinationLevel:destinationOrigin:",
            from.obj => Id, 0 => usize, 0 => usize, MtlOrigin { x: 0, y: 0, z: 0 } => MtlOrigin, MtlSize { w: from.w as usize, h: from.h as usize, d: 1 } => MtlSize, to.obj => Id, 0 => usize, 0 => usize,
            MtlOrigin { x: 0, y: 0, z: 0 } => MtlOrigin);
        msg!((); blit, "generateMipmapsForTexture:", to.obj => Id);
    }

    fn mip_pair(&self, from: TexId, to: TexId) -> bool {
        match (self.texs.get(from), self.texs.get(to)) {
            (Some(f), Some(t)) => from != to && f.w == t.w && f.h == t.h && f.format == t.format && t.levels > 1,
            _ => false,
        }
    }

    /// Queues, after the pixels still on their way: level 0 of `from` copied into `to` (a
    /// `*Mips` texture of its size and format) and the rest of the chain made from it.
    pub fn upload_mip_copy(&mut self, from: TexId, to: TexId) -> bool {
        if !self.mip_pair(from, to) {
            return false;
        }
        let _pool = Pool::new();
        let blit = self.up_blit();
        if blit.is_null() {
            return false;
        }
        if let (Some(f), Some(t)) = (self.texs.get(from), self.texs.get(to)) {
            Gpu::copy_and_mips(blit, f, t);
        }
        true
    }

    // ---- the frame's own blits (between its passes) ----

    /// The same mip copy in the recording, between passes.
    pub fn blit_mip_copy(&mut self, from: TexId, to: TexId) -> bool {
        if self.cb.is_null() || !self.mip_pair(from, to) {
            return false;
        }
        self.end_pass();
        let _pool = Pool::new();
        let bl = msg!(Id; self.cb, "blitCommandEncoder");
        if bl.is_null() {
            return false;
        }
        if let (Some(f), Some(t)) = (self.texs.get(from), self.texs.get(to)) {
            Gpu::copy_and_mips(bl, f, t);
        }
        msg!((); bl, "endEncoding");
        true
    }

    /// Copies a rectangle of `src` to the corner of `dst` (a backdrop; the retained frame
    /// to the drawable), between passes. False when it does not fit or the formats differ.
    pub fn blit_copy(&mut self, src: TexId, x: i32, y: i32, w: i32, h: i32, dst: TexId) -> bool {
        let (Some(s), Some(d)) = (self.texs.get(src), self.texs.get(dst)) else { return false };
        let inside = x >= 0 && y >= 0 && w > 0 && h > 0 && x.checked_add(w).is_some_and(|e| e <= s.w) && y.checked_add(h).is_some_and(|e| e <= s.h) && w <= d.w && h <= d.h;
        if self.cb.is_null() || !inside || src == dst || s.format != d.format {
            return false;
        }
        let (sobj, dobj) = (s.obj, d.obj);
        self.end_pass();
        let _pool = Pool::new();
        let bl = msg!(Id; self.cb, "blitCommandEncoder");
        if bl.is_null() {
            return false;
        }
        msg!((); bl, "copyFromTexture:sourceSlice:sourceLevel:sourceOrigin:sourceSize:toTexture:destinationSlice:destinationLevel:destinationOrigin:",
            sobj => Id, 0 => usize, 0 => usize, MtlOrigin { x: x as usize, y: y as usize, z: 0 } => MtlOrigin, MtlSize { w: w as usize, h: h as usize, d: 1 } => MtlSize, dobj => Id, 0 => usize, 0 => usize,
            MtlOrigin { x: 0, y: 0, z: 0 } => MtlOrigin);
        msg!((); bl, "endEncoding");
        true
    }

    /// A blit of a w x h rectangle of `tex` at (x, y) into a new shared buffer, four bytes
    /// a pixel, in the recording.
    pub fn blit_out(&mut self, tex: TexId, x: i32, y: i32, w: i32, h: i32) -> Option<BufId> {
        let t = self.texs.get(tex)?;
        let inside = x >= 0 && y >= 0 && w > 0 && h > 0 && x.checked_add(w).is_some_and(|e| e <= t.w) && y.checked_add(h).is_some_and(|e| e <= t.h);
        if self.cb.is_null() || !inside {
            return None;
        }
        let tobj = t.obj;
        let row = w as usize * 4;
        let out = self.create_buffer(row * h as usize, false)?;
        let oobj = self.bufs.get(out)?.obj;
        self.end_pass();
        let _pool = Pool::new();
        let bl = msg!(Id; self.cb, "blitCommandEncoder");
        if bl.is_null() {
            self.free_buffer(out);
            return None;
        }
        msg!((); bl, "copyFromTexture:sourceSlice:sourceLevel:sourceOrigin:sourceSize:toBuffer:destinationOffset:destinationBytesPerRow:destinationBytesPerImage:",
            tobj => Id, 0 => usize, 0 => usize, MtlOrigin { x: x as usize, y: y as usize, z: 0 } => MtlOrigin, MtlSize { w: w as usize, h: h as usize, d: 1 } => MtlSize, oobj => Id, 0 => usize, row => usize,
            row * h as usize => usize);
        msg!((); bl, "endEncoding");
        Some(out)
    }

    // ---- a render pass ----

    /// A render pass into `tex`: cleared to `clear`, or (None) loading what it holds; with
    /// the viewport and the scissor over all of it, and `stencil`, when given, cleared to 0
    /// and not kept.
    pub fn begin_pass(&mut self, tex: TexId, clear: Option<[f32; 4]>, stencil: Option<TexId>) -> bool {
        let Some(t) = self.texs.get(tex) else { return false };
        let st = stencil.and_then(|s| self.texs.get(s));
        if self.cb.is_null() || !t.render_target || stencil.is_some() != st.is_some() || st.is_some_and(|s| s.format != MTL_PIXEL_FORMAT_STENCIL8 || s.w != t.w || s.h != t.h) {
            return false;
        }
        let (tobj, sobj, w, h) = (t.obj, st.map(|s| s.obj), t.w, t.h);
        self.end_pass();
        let _pool = Pool::new();
        let rp = msg!(Id; class(c"MTLRenderPassDescriptor"), "renderPassDescriptor");
        let ca = msg!(Id; msg!(Id; rp, "colorAttachments"), "objectAtIndexedSubscript:", 0 => usize);
        msg!((); ca, "setTexture:", tobj => Id);
        msg!((); ca, "setLoadAction:", if clear.is_some() { MTL_LOAD_ACTION_CLEAR } else { MTL_LOAD_ACTION_LOAD } => usize);
        msg!((); ca, "setStoreAction:", MTL_STORE_ACTION_STORE => usize);
        if let Some(c) = clear {
            msg!((); ca, "setClearColor:", MtlClearColor { r: c[0] as f64, g: c[1] as f64, b: c[2] as f64, a: c[3] as f64 } => MtlClearColor);
        }
        if let Some(sobj) = sobj {
            let sa = msg!(Id; rp, "stencilAttachment");
            msg!((); sa, "setTexture:", sobj => Id);
            msg!((); sa, "setLoadAction:", MTL_LOAD_ACTION_CLEAR => usize);
            msg!((); sa, "setStoreAction:", MTL_STORE_ACTION_DONT_CARE => usize);
            msg!((); sa, "setClearStencil:", 0 => u32);
        }
        self.enc = retain(msg!(Id; self.cb, "renderCommandEncoderWithDescriptor:", rp => Id));
        if self.enc.is_null() {
            return false;
        }
        msg!((); self.enc, "setViewport:", MtlViewport { x: 0.0, y: 0.0, w: w as f64, h: h as f64, near: 0.0, far: 1.0 } => MtlViewport);
        msg!((); self.enc, "setScissorRect:", MtlScissorRect { x: 0, y: 0, w: w as usize, h: h as usize } => MtlScissorRect);
        msg!((); self.enc, "setCullMode:", 0 => usize);
        msg!((); self.enc, "setFragmentSamplerState:atIndex:", self.samplers[Smp::Linear as usize] => Id, 0 => usize);
        self.pass = Some(OpenPass { w, h, stencil: sobj.is_some() });
        true
    }

    pub fn in_pass(&self) -> bool {
        self.pass.is_some()
    }

    pub fn end_pass(&mut self) {
        if !self.enc.is_null() {
            msg!((); self.enc, "endEncoding");
            release(self.enc);
        }
        self.enc = null_mut();
        self.pass = None;
    }

    /// The scissor, which may not leave the target: false (and unchanged) when it would.
    pub fn set_scissor(&mut self, x: i32, y: i32, w: i32, h: i32) -> bool {
        let Some(p) = self.pass else { return false };
        if x < 0 || y < 0 || w <= 0 || h <= 0 || x.checked_add(w).is_none_or(|e| e > p.w) || y.checked_add(h).is_none_or(|e| e > p.h) {
            return false;
        }
        msg!((); self.enc, "setScissorRect:", MtlScissorRect { x: x as usize, y: y as usize, w: w as usize, h: h as usize } => MtlScissorRect);
        true
    }

    /// Binds a pipeline made for the kind of pass that is open.
    pub fn set_pipeline(&mut self, id: PipeId) -> bool {
        let (Some(pass), Some(p)) = (self.pass, self.pipes.get(id)) else { return false };
        if p.stencil != pass.stencil {
            return false;
        }
        msg!((); self.enc, "setRenderPipelineState:", p.obj => Id);
        true
    }

    pub fn set_stencil_state(&mut self, id: StencilId) -> bool {
        let (Some(_), Some(&s)) = (self.pass, self.stencils.get(id)) else { return false };
        msg!((); self.enc, "setDepthStencilState:", s => Id);
        msg!((); self.enc, "setStencilReferenceValue:", 0 => u32);
        true
    }

    /// The vertices, from `offset` of a buffer.
    pub fn set_vertex_buffer(&mut self, id: BufId, offset: usize) -> bool {
        let (Some(_), Some(b)) = (self.pass, self.bufs.get(id)) else { return false };
        if offset > b.len {
            return false;
        }
        msg!((); self.enc, "setVertexBuffer:offset:atIndex:", b.obj => Id, offset => usize, 0 => usize);
        true
    }

    /// Bytes for the vertex stage: index 0 the vertices of a quad, 1 its uniform block.
    pub fn set_vertex_bytes(&mut self, data: &[u8], index: usize) -> bool {
        if self.pass.is_none() || data.is_empty() || data.len() > 4096 || index > 1 {
            return false;
        }
        msg!((); self.enc, "setVertexBytes:length:atIndex:", data.as_ptr().cast() => *const c_void, data.len() => usize, index => usize);
        true
    }

    /// The fragment stage's uniform block.
    pub fn set_fragment_bytes(&mut self, data: &[u8]) -> bool {
        if self.pass.is_none() || data.is_empty() || data.len() > 4096 {
            return false;
        }
        msg!((); self.enc, "setFragmentBytes:length:atIndex:", data.as_ptr().cast() => *const c_void, data.len() => usize, 0 => usize);
        true
    }

    /// A texture for the fragment stage: index 0, or 3..=5 (with the linear sampler there).
    pub fn set_fragment_texture(&mut self, tex: TexId, index: usize) -> bool {
        let (Some(_), Some(t)) = (self.pass, self.texs.get(tex)) else { return false };
        if index != 0 && !(3..=5).contains(&index) {
            return false;
        }
        msg!((); self.enc, "setFragmentTexture:atIndex:", t.obj => Id, index => usize);
        if index != 0 {
            msg!((); self.enc, "setFragmentSamplerState:atIndex:", self.samplers[Smp::Linear as usize] => Id, index => usize);
        }
        true
    }

    /// How texture 0 is sampled.
    pub fn set_sampler(&mut self, s: Smp) -> bool {
        if self.pass.is_none() {
            return false;
        }
        let smp = if self.make_sampler(s) { self.samplers[s as usize] } else { self.samplers[Smp::Linear as usize] };
        msg!((); self.enc, "setFragmentSamplerState:atIndex:", smp => Id, 0 => usize);
        true
    }

    /// `count` vertices from the start of what is bound at index 0.
    pub fn draw(&mut self, count: usize) -> bool {
        if self.pass.is_none() {
            return false;
        }
        msg!((); self.enc, "drawPrimitives:vertexStart:vertexCount:", MTL_PRIMITIVE_TYPE_TRIANGLE => usize, 0 => usize, count => usize);
        true
    }

    /// `count` 32-bit indices from byte `offset` of `ibuf`: refused unless they lie inside it.
    pub fn draw_indexed(&mut self, count: usize, ibuf: BufId, offset: usize) -> bool {
        let (Some(_), Some(b)) = (self.pass, self.bufs.get(ibuf)) else { return false };
        if count.checked_mul(4).and_then(|n| n.checked_add(offset)).is_none_or(|e| e > b.len) {
            return false;
        }
        msg!((); self.enc, "drawIndexedPrimitives:indexCount:indexType:indexBuffer:indexBufferOffset:", MTL_PRIMITIVE_TYPE_TRIANGLE => usize, count => usize, MTL_INDEX_TYPE_UINT32 => usize, b.obj => Id, offset => usize);
        true
    }

    // ---- the window ----

    fn drop_drawable(&mut self) {
        if let Some(t) = self.drawable_tex.take().and_then(|t| self.texs.take(t)) {
            release(t.obj);
        }
        release(self.drawable);
        self.drawable = null_mut();
    }

    /// Takes the layer's next drawable for the frame being recorded; its texture's id, or
    /// None when the layer has none to give. The layer is made to use this device and
    /// BGRA8, and to let its drawables be read and copied into when `readable`.
    ///
    /// # Safety
    /// `layer` is a live CAMetalLayer.
    pub unsafe fn next_drawable(&mut self, layer: Layer, readable: bool) -> Option<TexId> {
        if layer.0 == 0 || self.cb.is_null() {
            return None;
        }
        let _pool = Pool::new();
        let l = layer.0 as Id;
        self.drop_drawable();
        if msg!(Id; l, "device") != self.dev {
            msg!((); l, "setDevice:", self.dev => Id);
        }
        if msg!(usize; l, "pixelFormat") != MTL_PIXEL_FORMAT_BGRA8_UNORM {
            msg!((); l, "setPixelFormat:", MTL_PIXEL_FORMAT_BGRA8_UNORM => usize);
        }
        if readable && msg!(u8; l, "framebufferOnly") != 0 {
            msg!((); l, "setFramebufferOnly:", 0 => u8);
        }
        let ds = msg!(CgSize; l, "drawableSize");
        if ds.w < 1.0 || ds.h < 1.0 {
            return None;
        }
        // nil after a second with none free, or for a layer being torn down
        let d = msg!(Id; l, "nextDrawable");
        if d.is_null() {
            return None;
        }
        let tex = msg!(Id; d, "texture");
        if tex.is_null() {
            return None;
        }
        self.drawable = retain(d);
        let (w, h) = (msg!(usize; tex, "width") as i32, msg!(usize; tex, "height") as i32);
        let id = self.texs.put(Tex { obj: retain(tex), w, h, levels: 1, format: MTL_PIXEL_FORMAT_BGRA8_UNORM, render_target: true });
        self.drawable_tex = Some(id);
        Some(id)
    }

    /// Whether the drawable can only be drawn into (not read, not copied into).
    pub fn drawable_framebuffer_only(&self) -> bool {
        match self.drawable_tex.and_then(|t| self.texs.get(t)) {
            Some(t) => msg!(u8; t.obj, "isFramebufferOnly") != 0,
            None => true,
        }
    }

    /// Schedules the drawable's presentation with the recording, and commits it.
    pub fn present_and_commit(&mut self) {
        if self.cb.is_null() {
            return;
        }
        let _pool = Pool::new();
        self.end_pass();
        let layer: Id = if self.drawable.is_null() { null_mut() } else { msg!(Id; self.drawable, "layer") };
        // A live resize: shown by the Core Animation transaction that resizes the window, which
        // wants it presented here, once its commands are scheduled.
        let in_transaction = !layer.is_null() && msg!(bool; layer, "presentsWithTransaction");
        if !self.drawable.is_null() && !in_transaction {
            msg!((); self.cb, "presentDrawable:", self.drawable => Id);
        }
        let cb = self.commit_now();
        if in_transaction {
            msg!((); cb, "waitUntilScheduled");
            msg!((); self.drawable, "present");
        }
        release(cb);
        self.drop_drawable();
    }

    /// Presents a drawable whose command buffer was already committed and waited for.
    pub fn present_now(&mut self) {
        let _pool = Pool::new();
        if !self.drawable.is_null() {
            msg!((); self.drawable, "present");
        }
        self.drop_drawable();
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let _pool = Pool::new();
        self.end_pass();
        release(self.cb);
        self.cb = null_mut();
        self.drop_drawable();
        if !self.gone {
            self.wait_idle();
        }
        release(self.up_blit);
        release(self.up_cb);
        release(self.last_cb);
        for s in self.slot_last {
            release(s);
        }
        for b in self.bufs.drain() {
            release(b.obj);
        }
        for t in self.texs.drain() {
            release(t.obj);
        }
        for f in self.funcs.drain() {
            release(f);
        }
        for p in self.pipes.drain() {
            release(p.obj);
        }
        for s in self.stencils.drain() {
            release(s);
        }
        for s in self.samplers {
            release(s);
        }
        self.video.free();
        release(self.vdesc);
        release(self.q);
        release(self.dev);
    }
}
