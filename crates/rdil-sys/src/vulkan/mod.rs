//! Vulkan behind a checked layer (DECISIONS.md D22), for rdil's Vulkan backend (DIL's
//! dil_vulkan.cpp). Vulkan checks nothing it is handed, so this module is not a thin
//! wrapper: [`Gpu`] owns every Vulkan object in arenas, hands out typed ids, and is the only
//! code that calls the driver. `raw` is the generated binding under it.
//!
//! What makes the surface safe:
//!
//! - **Ids, not handles.** An id names a slot and its generation; a stale or foreign id is
//!   refused (the call does nothing and says so). No handle leaves this module.
//! - **Nothing a frame may still use is freed.** `free_*` forgets the id at once and
//!   retires the object with the frame slot being recorded; it is destroyed when that slot
//!   is next begun, after its fence has signalled -- by when the frame recorded with it and
//!   the one before have both finished. (DIL keeps `dead` lists by hand for this.)
//! - **Memory is never lent.** A buffer is written and read through bounds-checked copies.
//! - **Commands are recorded only in the state they need**: a pass open on a live
//!   framebuffer, a pipeline made for that kind of pass, the scissor inside the target,
//!   draws inside the bound buffers, dynamic offsets inside the uniform buffer. The device
//!   is made with `robustBufferAccess` when it has it, so an index past the vertex buffer
//!   is defined too (without it, the indices are the draw list's own, which rdil builds).
//! - **Image layouts follow the render passes** this module makes; the copies between them
//!   are whole operations here (a backdrop copy, a mip chain, a read-back) with the
//!   transitions DIL records around each.
//!
//! One `unsafe` constructor remains: a windowed `Gpu` takes the host's window-system
//! objects, which only the host can vouch for.
//!
//! The entry points are loaded at run time (libvulkan.so.1 / vulkan-1.dll): a machine with
//! no Vulkan simply has none.

// Every block below is a Vulkan call (or a struct handed to one) on objects this module
// made and still holds, with counts and pointers taken from live Rust values: the argument
// above, once, rather than at each of some three hundred calls.
#![allow(clippy::undocumented_unsafe_blocks, clippy::too_many_arguments)]

mod raw;

use core::ffi::{CStr, c_char, c_void};
use core::ptr::{null, null_mut};
use raw::*;

/// How a call failed: what was asked, and the VkResult (0 when the driver was not the one
/// to refuse).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure {
    pub what: &'static str,
    pub result: i32,
}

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
    /// A host-visible buffer.
    BufId,
    /// An image, its memory and its view.
    ImageId,
    /// A framebuffer over one image (and a stencil).
    FbId,
    /// A descriptor set.
    SetId,
    /// A shader module.
    ModuleId,
    /// A graphics pipeline.
    PipeId,
}

/// Slots with a generation each: an id is good only for the object it was given for.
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
    b: u64,
    m: u64,
    map: *mut u8,
    size: u64,
}

struct Image {
    img: u64,
    mem: u64,
    view: u64,
    w: i32,
    h: i32,
    levels: u32,
    format: u32,
    /// false for a swapchain's image: the swapchain's to destroy
    owned: bool,
}

struct Fb {
    fb: u64,
    stencil: bool,
    w: i32,
    h: i32,
}

#[derive(Clone, Copy)]
struct RawSet {
    set: u64,
}

struct Pipe {
    p: u64,
    stencil: bool,
}

enum Retired {
    Buf(Buf),
    Image(Image),
    Fb(u64),
    Set(RawSet),
    Pipe(u64),
    Module(u64),
}

/// What a buffer is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufUse {
    Vertex,
    Index,
    Uniform,
    /// pixels on their way to an image
    Stage,
    /// pixels read back from one
    ReadBack,
}

/// What an image is for: its format and usage follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageUse {
    /// a picture: RGBA, sampled, uploaded into
    Texture,
    /// one channel read as (r, r, r, r): the font atlas
    TextureR8,
    /// a picture with a mip chain: also copied and blitted
    TextureMips,
    /// a layer: drawn into, sampled, copied from (the device's colour format)
    Target,
    /// a layer's copy with a mip chain: sampled, copied and blitted, never drawn into
    TargetMips,
    /// the copy a blend mode reads: sampled, copied into
    Backdrop,
    /// drawn into and copied from: a headless frame, the retained frame
    Screen,
    /// a layer's stencil
    Stencil,
}

/// The render passes: what a pass leaves its image as, cleared first or (`*Load`) keeping
/// what is there; `Stencil` is a layer with a stencil, both cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    Layer,
    Present,
    Xfer,
    LayerLoad,
    PresentLoad,
    XferLoad,
    Stencil,
}

impl Pass {
    fn base(self) -> Pass {
        match self {
            Pass::LayerLoad => Pass::Layer,
            Pass::PresentLoad => Pass::Present,
            Pass::XferLoad => Pass::Xfer,
            p => p,
        }
    }
    fn final_layout(self) -> u32 {
        match self.base() {
            Pass::Present => VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
            Pass::Xfer => VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
            _ => VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
        }
    }
}

/// Which sampler a set reads its image with.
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
    pub compare_mask: u32,
    pub write_mask: u32,
}

/// A pipeline for a layer with a stencil: whether it tests, and what each face does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StencilState {
    pub test: bool,
    pub front: StencilFace,
    pub back: StencilFace,
}

/// A pipeline: its two stages, how it blends, and (for `Pass::Stencil`) its stencil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipeDesc {
    pub vert: ModuleId,
    pub frag: ModuleId,
    pub blend: bool,
    pub src_color: Factor,
    pub dst_color: Factor,
    pub src_alpha: Factor,
    pub dst_alpha: Factor,
    /// VK_BLEND_OP_MAX for the colour rather than ADD
    pub color_max: bool,
    pub write_color: bool,
    pub stencil: Option<StencilState>,
}

/// Pixels staged in a buffer for a rectangle of an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Upload {
    pub stage: BufId,
    pub image: ImageId,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// the image has never been written: its layout is still undefined
    pub fresh: bool,
}

/// The window a windowed `Gpu` presents to: the host's own objects, as numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeWindow {
    /// wl_display*, wl_surface*
    Wayland { display: usize, surface: usize },
    /// Display*, Window
    Xlib { display: usize, window: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Discrete,
    Integrated,
    Software,
    Other,
}

/// What became of a submit, an acquire or a present.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// done, and the swapchain should be made again before the next frame
    Suboptimal,
    /// the swapchain no longer fits the window
    OutOfDate,
    /// the device is gone
    Lost,
    Failed,
}

#[derive(Default)]
struct FrameSlot {
    cmd: usize,
    fence: u64,
    acquire: u64,
    fence_pending: bool,
    retired: Vec<Retired>,
}

#[derive(Clone, Copy)]
struct OpenPass {
    stencil: bool,
    w: i32,
    h: i32,
}

#[derive(Default)]
struct Rec {
    open: bool,
    pass: Option<OpenPass>,
    pipe: bool,
    set: bool,
    /// the bound vertex buffer's bytes past the bound offset, and the index buffer's
    vbytes: Option<u64>,
    ibytes: Option<u64>,
}

// ---- the library ----

struct Lib(*mut c_void);

#[cfg(windows)]
impl Lib {
    fn open() -> Option<Lib> {
        let name: Vec<u16> = "vulkan-1.dll\0".encode_utf16().collect();
        let h = unsafe { crate::win32::LoadLibraryExW(name.as_ptr(), null_mut(), crate::win32::LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if h.is_null() { None } else { Some(Lib(h)) }
    }
    fn sym(&self, name: &CStr) -> *mut c_void {
        unsafe { crate::win32::GetProcAddress(self.0, name.as_ptr()) }
    }
}

#[cfg(not(windows))]
mod dl {
    use core::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        pub fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        pub fn dlclose(handle: *mut c_void) -> c_int;
    }
    pub const RTLD_NOW: c_int = 2;
}

#[cfg(not(windows))]
impl Lib {
    fn open() -> Option<Lib> {
        let h = unsafe { dl::dlopen(c"libvulkan.so.1".as_ptr(), dl::RTLD_NOW) };
        if h.is_null() { None } else { Some(Lib(h)) }
    }
    fn sym(&self, name: &CStr) -> *mut c_void {
        unsafe { dl::dlsym(self.0, name.as_ptr()) }
    }
}

#[cfg(not(windows))]
impl Drop for Lib {
    fn drop(&mut self) {
        unsafe { dl::dlclose(self.0) };
    }
}

/// VK_KHR_wayland_surface / VK_KHR_xlib_surface, as the specification lays them out.
#[repr(C)]
struct WaylandSurfaceCreateInfo {
    s_type: u32,
    next: *const c_void,
    flags: u32,
    display: *mut c_void,
    surface: *mut c_void,
}

#[repr(C)]
struct XlibSurfaceCreateInfo {
    s_type: u32,
    next: *const c_void,
    flags: u32,
    dpy: *mut c_void,
    window: core::ffi::c_ulong,
}

type CreateSurface<T> = unsafe extern "system" fn(*mut c_void, *const T, *const c_void, *mut u64) -> i32;

/// Calls an entry point of the table. Every one a `Gpu` uses was found when it was made
/// (`Gpu::make` fails otherwise; the swapchain's when it has a surface), so a missing one
/// is this module's own mistake.
macro_rules! vk {
    ($t:expr, $f:ident($($a:expr),* $(,)?)) => {
        match $t.$f {
            Some(f) => unsafe { f($($a),*) },
            None => unreachable!(),
        }
    };
}

/// A device, and everything made on it.
pub struct Gpu {
    t: Table,
    inst: *mut c_void,
    pd: *mut c_void,
    dev: *mut c_void,
    q: *mut c_void,
    qfam: u32,
    mem: VkPhysicalDeviceMemoryProperties,
    props: VkPhysicalDeviceProperties,

    surface: u64,
    swap: u64,
    swap_w: i32,
    swap_h: i32,
    /// the size the host asked for when it was made, which the surface may not have given
    swap_asked: (i32, i32),
    swap_imgs: Vec<ImageId>,
    swap_fbs: Vec<FbId>,
    swap_done: Vec<u64>,
    swap_dirty: bool,
    swap_can_dst: bool,
    swap_index: u32,
    incremental: bool,
    color: u32,
    /// the swapchain's present mode, chosen with the colour format
    present_mode: u32,

    /// by `Pass`; the stencil pass (and its format) made when first asked
    rp: [u64; 7],
    stencil_fmt: u32,
    stencil_tried: bool,
    dsl: u64,
    pl: u64,
    samplers: [u64; 3],
    pools: Vec<u64>,
    pool_used: u32,
    /// sets of destroyed textures, rewritten for new ones
    free_sets: Vec<RawSet>,
    cpool: u64,
    slots: [FrameSlot; 2],
    slot: usize,
    rec: Rec,

    bufs: Arena<Buf>,
    images: Arena<Image>,
    fbs: Arena<Fb>,
    sets: Arena<RawSet>,
    modules: Arena<u64>,
    pipes: Arena<Pipe>,
    failure: Option<Failure>,
    // (declared last: the library goes after everything made from it)
    _lib: Lib,
}

fn name_of(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn is_cpu(p: &VkPhysicalDeviceProperties) -> bool {
    p.deviceType == VK_PHYSICAL_DEVICE_TYPE_CPU
}

/// DIL_VULKAN_DEVICE: a substring of the device's name, or "cpu" / "llvmpipe" / "lavapipe"
/// for the software one, which is taken only when asked for.
fn wanted(p: &VkPhysicalDeviceProperties, want: Option<&str>) -> bool {
    match want.filter(|w| !w.is_empty()) {
        None => !is_cpu(p),
        Some("cpu" | "lavapipe" | "llvmpipe") => is_cpu(p),
        Some(w) => name_of(&p.deviceName).contains(w),
    }
}

fn rank(p: &VkPhysicalDeviceProperties) -> i32 {
    match p.deviceType {
        VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU => 4,
        VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU => 3,
        VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU => 2,
        _ => 1,
    }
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

const COLOR_RANGE: VkImageSubresourceRange = VkImageSubresourceRange { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, baseMipLevel: 0, levelCount: 1, baseArrayLayer: 0, layerCount: 1 };
const COLOR_LAYER: VkImageSubresourceLayers = VkImageSubresourceLayers { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, mipLevel: 0, baseArrayLayer: 0, layerCount: 1 };
const XFER: u32 = VK_PIPELINE_STAGE_TRANSFER_BIT;
const FRAG: u32 = VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT;
const OUTPUT: u32 = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;

impl Gpu {
    /// A device with no window: frames are drawn into images and read back.
    /// `want_device` is DIL_VULKAN_DEVICE's value. None where there is no Vulkan or no
    /// device to use.
    pub fn new(want_device: Option<&str>) -> Option<Gpu> {
        Gpu::make(want_device, None)
    }

    /// A device that presents to `window`.
    ///
    /// # Safety
    /// `window` names live window-system objects (a connected display and one of its
    /// surfaces or windows) that outlive the `Gpu`.
    pub unsafe fn new_windowed(want_device: Option<&str>, window: NativeWindow) -> Option<Gpu> {
        Gpu::make(want_device, Some(window))
    }

    fn make(want_device: Option<&str>, window: Option<NativeWindow>) -> Option<Gpu> {
        let lib = Lib::open()?;
        let mut t = Table::default();
        let gipa = lib.sym(c"vkGetInstanceProcAddr");
        if gipa.is_null() {
            return None;
        }
        // (the loader's one exported entry point, as its own type)
        t.vkGetInstanceProcAddr = Some(unsafe { core::mem::transmute::<*mut c_void, PFN_vkGetInstanceProcAddr>(gipa) });
        let load = |t: &mut Table, inst: *mut c_void, names: &[&CStr]| {
            let mut good = true;
            for n in names {
                let f = vk!(t, vkGetInstanceProcAddr(inst, n.as_ptr()));
                good = f.is_some() && t.set(n, f) && good;
            }
            good
        };
        if !load(&mut t, null_mut(), GLOBAL_FNS) {
            return None;
        }

        // the instance: the surface extensions for the window, when the loader has them
        let mut exts: Vec<*const c_char> = Vec::new();
        let mut have_surface_ext = false;
        if let Some(win) = window {
            let mut n = 0u32;
            vk!(t, vkEnumerateInstanceExtensionProperties(null(), &mut n, null_mut()));
            let mut have = vec![VkExtensionProperties::default(); n as usize];
            vk!(t, vkEnumerateInstanceExtensionProperties(null(), &mut n, have.as_mut_ptr()));
            let has = |e: &CStr| have.iter().take(n as usize).any(|p| name_of(&p.extensionName).as_bytes() == e.to_bytes());
            let plat = if matches!(win, NativeWindow::Wayland { .. }) { c"VK_KHR_wayland_surface" } else { c"VK_KHR_xlib_surface" };
            if has(c"VK_KHR_surface") && has(plat) {
                exts.push(c"VK_KHR_surface".as_ptr());
                exts.push(plat.as_ptr());
                have_surface_ext = true;
            }
        }
        let app = VkApplicationInfo { sType: VK_STRUCTURE_TYPE_APPLICATION_INFO, pApplicationName: c"DIL".as_ptr(), apiVersion: VK_API_VERSION_1_0, ..Default::default() };
        let ii = VkInstanceCreateInfo { sType: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, pApplicationInfo: &app, enabledExtensionCount: exts.len() as u32, ppEnabledExtensionNames: exts.as_ptr(), ..Default::default() };
        let mut inst = null_mut();
        if vk!(t, vkCreateInstance(&ii, null(), &mut inst)) != VK_SUCCESS || inst.is_null() {
            return None;
        }
        // from here a failure must destroy the instance: a guard does
        struct Half {
            t: Table,
            inst: *mut c_void,
            surface: u64,
            dev: *mut c_void,
        }
        impl Drop for Half {
            fn drop(&mut self) {
                if !self.dev.is_null() && self.t.vkDestroyDevice.is_some() {
                    vk!(self.t, vkDestroyDevice(self.dev, null()));
                }
                if self.surface != 0 && self.t.vkDestroySurfaceKHR.is_some() {
                    vk!(self.t, vkDestroySurfaceKHR(self.inst, self.surface, null()));
                }
                if self.t.vkDestroyInstance.is_some() {
                    vk!(self.t, vkDestroyInstance(self.inst, null()));
                } else if let Some(get) = self.t.vkGetInstanceProcAddr {
                    // (not even that was loaded yet)
                    let f = unsafe { get(self.inst, c"vkDestroyInstance".as_ptr()) };
                    if let Some(f) = f {
                        unsafe { core::mem::transmute::<unsafe extern "system" fn(), PFN_vkDestroyInstance>(f)(self.inst, null()) };
                    }
                }
            }
        }
        let mut half = Half { t, inst, surface: 0, dev: null_mut() };
        let mut good = load(&mut t, inst, INSTANCE_FNS);
        if have_surface_ext {
            good = load(&mut t, inst, SURFACE_FNS) && good;
        }
        half.t = t;
        if !good {
            return None;
        }

        // the window's surface, so the device can be chosen for it
        let mut surface = 0u64;
        if let (true, Some(win)) = (have_surface_ext, window) {
            let r = match win {
                NativeWindow::Wayland { display, surface: s } => match vk!(t, vkGetInstanceProcAddr(inst, c"vkCreateWaylandSurfaceKHR".as_ptr())) {
                    Some(f) => {
                        let si = WaylandSurfaceCreateInfo { s_type: 1000006000, next: null(), flags: 0, display: display as *mut c_void, surface: s as *mut c_void };
                        unsafe { core::mem::transmute::<unsafe extern "system" fn(), CreateSurface<WaylandSurfaceCreateInfo>>(f)(inst, &si, null(), &mut surface) }
                    }
                    None => VK_ERROR_INITIALIZATION_FAILED,
                },
                NativeWindow::Xlib { display, window: w } => match vk!(t, vkGetInstanceProcAddr(inst, c"vkCreateXlibSurfaceKHR".as_ptr())) {
                    Some(f) => {
                        let si = XlibSurfaceCreateInfo { s_type: 1000004000, next: null(), flags: 0, dpy: display as *mut c_void, window: w as core::ffi::c_ulong };
                        unsafe { core::mem::transmute::<unsafe extern "system" fn(), CreateSurface<XlibSurfaceCreateInfo>>(f)(inst, &si, null(), &mut surface) }
                    }
                    None => VK_ERROR_INITIALIZATION_FAILED,
                },
            };
            if r != VK_SUCCESS {
                surface = 0; // headless only
            }
            half.surface = surface;
        }

        // the physical device: a discrete GPU, then an integrated one; the software one
        // only when asked
        let mut nd = 0u32;
        vk!(t, vkEnumeratePhysicalDevices(inst, &mut nd, null_mut()));
        let mut devs = vec![null_mut(); nd as usize];
        vk!(t, vkEnumeratePhysicalDevices(inst, &mut nd, devs.as_mut_ptr()));
        let mut best: Option<(*mut c_void, i32, u32)> = None;
        for &d in devs.iter().take(nd as usize) {
            let mut p = VkPhysicalDeviceProperties::default();
            vk!(t, vkGetPhysicalDeviceProperties(d, &mut p));
            if !wanted(&p, want_device) {
                continue;
            }
            let mut nq = 0u32;
            vk!(t, vkGetPhysicalDeviceQueueFamilyProperties(d, &mut nq, null_mut()));
            let mut qs = vec![VkQueueFamilyProperties::default(); nq as usize];
            vk!(t, vkGetPhysicalDeviceQueueFamilyProperties(d, &mut nq, qs.as_mut_ptr()));
            let fam = (0..nq).find(|&q| {
                if qs[q as usize].queueFlags & VK_QUEUE_GRAPHICS_BIT == 0 {
                    return false;
                }
                if surface != 0 {
                    let mut sup = VK_FALSE;
                    vk!(t, vkGetPhysicalDeviceSurfaceSupportKHR(d, q, surface, &mut sup));
                    return sup != VK_FALSE;
                }
                true
            });
            let Some(fam) = fam else { continue };
            if best.is_none_or(|b| rank(&p) > b.1) {
                best = Some((d, rank(&p), fam));
            }
        }
        let (pd, _, qfam) = best?;
        let mut props = VkPhysicalDeviceProperties::default();
        let mut mem = VkPhysicalDeviceMemoryProperties::default();
        vk!(t, vkGetPhysicalDeviceProperties(pd, &mut props));
        vk!(t, vkGetPhysicalDeviceMemoryProperties(pd, &mut mem));

        // the device, with the swapchain extension when it presents
        let present = surface != 0;
        let mut dexts: Vec<*const c_char> = Vec::new();
        let mut incremental = false;
        if present {
            dexts.push(c"VK_KHR_swapchain".as_ptr());
            let mut ne = 0u32;
            vk!(t, vkEnumerateDeviceExtensionProperties(pd, null(), &mut ne, null_mut()));
            let mut have = vec![VkExtensionProperties::default(); ne as usize];
            if ne != 0 {
                vk!(t, vkEnumerateDeviceExtensionProperties(pd, null(), &mut ne, have.as_mut_ptr()));
            }
            incremental = have.iter().take(ne as usize).any(|e| name_of(&e.extensionName) == "VK_KHR_incremental_present");
            if incremental {
                dexts.push(c"VK_KHR_incremental_present".as_ptr());
            }
        }
        // (rdil's own: reads past a buffer's end are defined where the device can make them so)
        let mut has = VkPhysicalDeviceFeatures::default();
        vk!(t, vkGetPhysicalDeviceFeatures(pd, &mut has));
        let features = VkPhysicalDeviceFeatures { robustBufferAccess: has.robustBufferAccess, ..Default::default() };
        let prio = 1.0f32;
        let qi = VkDeviceQueueCreateInfo { sType: VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, queueFamilyIndex: qfam, queueCount: 1, pQueuePriorities: &prio, ..Default::default() };
        let di = VkDeviceCreateInfo {
            sType: VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,
            queueCreateInfoCount: 1,
            pQueueCreateInfos: &qi,
            enabledExtensionCount: dexts.len() as u32,
            ppEnabledExtensionNames: dexts.as_ptr(),
            pEnabledFeatures: &features,
            ..Default::default()
        };
        let mut dev = null_mut();
        if vk!(t, vkCreateDevice(pd, &di, null(), &mut dev)) != VK_SUCCESS || dev.is_null() {
            return None;
        }
        half.dev = dev;
        let load_dev = |t: &mut Table, names: &[&CStr]| {
            let mut good = true;
            for n in names {
                let f = vk!(t, vkGetDeviceProcAddr(dev, n.as_ptr()));
                good = f.is_some() && t.set(n, f) && good;
            }
            good
        };
        good = load_dev(&mut t, DEVICE_FNS);
        if present {
            good = load_dev(&mut t, SWAPCHAIN_FNS) && good;
        }
        half.t = t;
        if !good {
            return None;
        }
        let mut q = null_mut();
        vk!(t, vkGetDeviceQueue(dev, qfam, 0, &mut q));

        // the colour format: the swapchain's when there is one, so every target and
        // pipeline agrees with it
        let mut color = VK_FORMAT_R8G8B8A8_UNORM;
        let mut present_mode = VK_PRESENT_MODE_FIFO_KHR; // always there
        if present {
            // On Wayland, MAILBOX when the surface has it: the host already paces each frame
            // by wl_surface.frame, and FIFO's present waits on wp_fifo_v1 barriers that a
            // compositor with nothing else to repaint (GNOME 50's mutter, headless) does
            // not clear for up to a minute. X11 keeps FIFO: it is that window's only pacing.
            if matches!(window, Some(NativeWindow::Wayland { .. })) {
                let mut nm = 0u32;
                vk!(t, vkGetPhysicalDeviceSurfacePresentModesKHR(pd, surface, &mut nm, null_mut()));
                let mut ms = vec![0u32; nm as usize];
                vk!(t, vkGetPhysicalDeviceSurfacePresentModesKHR(pd, surface, &mut nm, ms.as_mut_ptr()));
                if ms[..(nm as usize).min(ms.len())].contains(&VK_PRESENT_MODE_MAILBOX_KHR) {
                    present_mode = VK_PRESENT_MODE_MAILBOX_KHR;
                }
            }
            let mut nf = 0u32;
            vk!(t, vkGetPhysicalDeviceSurfaceFormatsKHR(pd, surface, &mut nf, null_mut()));
            let mut fs = vec![VkSurfaceFormatKHR::default(); nf as usize];
            vk!(t, vkGetPhysicalDeviceSurfaceFormatsKHR(pd, surface, &mut nf, fs.as_mut_ptr()));
            let found = [VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_R8G8B8A8_UNORM].into_iter().find(|&want| fs.iter().any(|f| f.format == want && f.colorSpace == VK_COLOR_SPACE_SRGB_NONLINEAR_KHR));
            match found {
                Some(f) => color = f,
                None if nf == 1 && fs[0].format == VK_FORMAT_UNDEFINED => {} // anything goes
                None => {
                    // no UNORM 8-bit colour format: presenting is off (headless only)
                    vk!(t, vkDestroySurfaceKHR(inst, surface, null()));
                    surface = 0;
                    half.surface = 0;
                }
            }
        }

        // from here the Gpu owns everything, and its Drop is what cleans up
        core::mem::forget(half);
        let mut g = Gpu {
            t,
            inst,
            pd,
            dev,
            q,
            qfam,
            mem,
            props,
            surface,
            swap: 0,
            swap_w: 0,
            swap_h: 0,
            swap_asked: (0, 0),
            swap_imgs: Vec::new(),
            swap_fbs: Vec::new(),
            swap_done: Vec::new(),
            swap_dirty: false,
            swap_can_dst: false,
            swap_index: 0,
            incremental,
            color,
            present_mode,
            rp: [0; 7],
            stencil_fmt: VK_FORMAT_UNDEFINED,
            stencil_tried: false,
            dsl: 0,
            pl: 0,
            samplers: [0; 3],
            pools: Vec::new(),
            pool_used: 0,
            free_sets: Vec::new(),
            cpool: 0,
            slots: [FrameSlot::default(), FrameSlot::default()],
            slot: 0,
            rec: Rec::default(),
            bufs: Arena::new(),
            images: Arena::new(),
            fbs: Arena::new(),
            sets: Arena::new(),
            modules: Arena::new(),
            pipes: Arena::new(),
            failure: None,
            _lib: lib,
        };
        g.make_fixed().then_some(g)
    }

    /// Render passes, the layout of resources, the sampler, the command pool and the two
    /// frames' command buffers, fences and semaphores.
    fn make_fixed(&mut self) -> bool {
        for (i, (fin, load)) in [
            (VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, false),
            (VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, false),
            (VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, false),
            (VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, true),
            (VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, true),
            (VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, true),
        ]
        .into_iter()
        .enumerate()
        {
            self.rp[i] = self.make_rp(fin, load);
        }
        let binding = |binding: u32, ty: u32, stage: u32| VkDescriptorSetLayoutBinding { binding, descriptorType: ty, descriptorCount: 1, stageFlags: stage, pImmutableSamplers: null() };
        // 3..5: more textures, written only into the sets of the draws that read them -- a
        // blend mode's backdrop, a ShaderEffect's own samplers -- and statically used by
        // no other pipeline, so the rest leave them unwritten
        let b = [
            binding(0, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, VK_SHADER_STAGE_FRAGMENT_BIT),
            binding(1, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC, VK_SHADER_STAGE_FRAGMENT_BIT),
            binding(2, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC, VK_SHADER_STAGE_VERTEX_BIT),
            binding(3, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, VK_SHADER_STAGE_FRAGMENT_BIT),
            binding(4, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, VK_SHADER_STAGE_FRAGMENT_BIT),
            binding(5, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, VK_SHADER_STAGE_FRAGMENT_BIT),
        ];
        let li = VkDescriptorSetLayoutCreateInfo { sType: VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, bindingCount: 6, pBindings: b.as_ptr(), ..Default::default() };
        let mut good = self.rp[0] != 0 && self.rp[1] != 0 && self.rp[2] != 0;
        if good {
            let r = vk!(self.t, vkCreateDescriptorSetLayout(self.dev, &li, null(), &mut self.dsl));
            good = self.ok(r, "vkCreateDescriptorSetLayout");
        }
        if good {
            let pli = VkPipelineLayoutCreateInfo { sType: VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, setLayoutCount: 1, pSetLayouts: &self.dsl, ..Default::default() };
            let r = vk!(self.t, vkCreatePipelineLayout(self.dev, &pli, null(), &mut self.pl));
            good = self.ok(r, "vkCreatePipelineLayout");
        }
        good = good && self.make_sampler(Smp::Linear);
        if good {
            let cpi = VkCommandPoolCreateInfo { sType: VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, flags: VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT, queueFamilyIndex: self.qfam, ..Default::default() };
            let r = vk!(self.t, vkCreateCommandPool(self.dev, &cpi, null(), &mut self.cpool));
            good = self.ok(r, "vkCreateCommandPool");
        }
        for i in 0..2 {
            if !good {
                break;
            }
            let ai = VkCommandBufferAllocateInfo { sType: VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, commandPool: self.cpool, level: VK_COMMAND_BUFFER_LEVEL_PRIMARY, commandBufferCount: 1, ..Default::default() };
            let fi = VkFenceCreateInfo { sType: VK_STRUCTURE_TYPE_FENCE_CREATE_INFO, ..Default::default() };
            let smi = VkSemaphoreCreateInfo { sType: VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO, ..Default::default() };
            let mut cmd = null_mut();
            let (ra, rf, rs) = (
                vk!(self.t, vkAllocateCommandBuffers(self.dev, &ai, &mut cmd)),
                vk!(self.t, vkCreateFence(self.dev, &fi, null(), &mut self.slots[i].fence)),
                vk!(self.t, vkCreateSemaphore(self.dev, &smi, null(), &mut self.slots[i].acquire)),
            );
            good = self.ok(ra, "vkAllocateCommandBuffers") && self.ok(rf, "vkCreateFence") && self.ok(rs, "vkCreateSemaphore");
            self.slots[i].cmd = cmd as usize;
        }
        good
    }

    fn ok(&mut self, r: i32, what: &'static str) -> bool {
        if r == VK_SUCCESS {
            return true;
        }
        self.failure = Some(Failure { what, result: r });
        false
    }

    fn refuse(&mut self, what: &'static str) {
        self.failure = Some(Failure { what, result: 0 });
    }

    /// The last failure, once: what to log.
    pub fn take_failure(&mut self) -> Option<Failure> {
        self.failure.take()
    }

    pub fn device_name(&self) -> String {
        name_of(&self.props.deviceName)
    }

    pub fn device_kind(&self) -> DeviceKind {
        match self.props.deviceType {
            VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU => DeviceKind::Discrete,
            VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU => DeviceKind::Integrated,
            VK_PHYSICAL_DEVICE_TYPE_CPU => DeviceKind::Software,
            _ => DeviceKind::Other,
        }
    }

    pub fn max_image_dimension(&self) -> u32 {
        self.props.limits.maxImageDimension2D
    }

    /// Whether the device's colour format is BGRA (a swapchain's) rather than RGBA.
    pub fn color_is_bgra(&self) -> bool {
        self.color == VK_FORMAT_B8G8R8A8_UNORM
    }

    /// Which of the two frames in flight is being (or was last) recorded.
    pub fn slot(&self) -> usize {
        self.slot
    }

    fn cmd(&self) -> *mut c_void {
        self.slots[self.slot].cmd as *mut c_void
    }

    fn retire(&mut self, r: Retired) {
        self.slots[self.slot].retired.push(r);
    }

    fn destroy(&mut self, r: Retired) {
        match r {
            Retired::Buf(b) => {
                if !b.map.is_null() {
                    vk!(self.t, vkUnmapMemory(self.dev, b.m));
                }
                if b.b != 0 {
                    vk!(self.t, vkDestroyBuffer(self.dev, b.b, null()));
                }
                if b.m != 0 {
                    vk!(self.t, vkFreeMemory(self.dev, b.m, null()));
                }
            }
            Retired::Image(i) => {
                if i.view != 0 {
                    vk!(self.t, vkDestroyImageView(self.dev, i.view, null()));
                }
                if i.owned && i.img != 0 {
                    vk!(self.t, vkDestroyImage(self.dev, i.img, null()));
                }
                if i.owned && i.mem != 0 {
                    vk!(self.t, vkFreeMemory(self.dev, i.mem, null()));
                }
            }
            Retired::Fb(f) => vk!(self.t, vkDestroyFramebuffer(self.dev, f, null())),
            // a destroyed texture's set, safe to rewrite now: the frame that could still
            // have been sampling it has signalled its fence
            Retired::Set(s) => self.free_sets.push(s),
            Retired::Pipe(p) => vk!(self.t, vkDestroyPipeline(self.dev, p, null())),
            Retired::Module(m) => vk!(self.t, vkDestroyShaderModule(self.dev, m, null())),
        }
    }

    // ---- memory, buffers, images ----

    fn find_memory(&self, type_bits: u32, want: u32) -> Option<u32> {
        (0..self.mem.memoryTypeCount).find(|&i| type_bits & (1 << i) != 0 && self.mem.memoryTypes[i as usize].propertyFlags & want == want)
    }

    /// A host-visible buffer of `size` bytes, mapped for as long as it lives.
    pub fn create_buffer(&mut self, size: u64, usage: BufUse) -> Option<BufId> {
        if size == 0 {
            self.refuse("a buffer of no bytes");
            return None;
        }
        let usage = match usage {
            BufUse::Vertex => VK_BUFFER_USAGE_VERTEX_BUFFER_BIT,
            BufUse::Index => VK_BUFFER_USAGE_INDEX_BUFFER_BIT,
            BufUse::Uniform => VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT,
            BufUse::Stage => VK_BUFFER_USAGE_TRANSFER_SRC_BIT,
            BufUse::ReadBack => VK_BUFFER_USAGE_TRANSFER_DST_BIT,
        };
        let mut b = Buf { b: 0, m: 0, map: null_mut(), size };
        let bi = VkBufferCreateInfo { sType: VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, size, usage, sharingMode: VK_SHARING_MODE_EXCLUSIVE, ..Default::default() };
        let mut good = self.ok(vk!(self.t, vkCreateBuffer(self.dev, &bi, null(), &mut b.b)), "vkCreateBuffer");
        if good {
            let mut mr = VkMemoryRequirements::default();
            vk!(self.t, vkGetBufferMemoryRequirements(self.dev, b.b, &mut mr));
            let ty = self.find_memory(mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
            let ai = VkMemoryAllocateInfo { sType: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, allocationSize: mr.size, memoryTypeIndex: ty.unwrap_or(0), ..Default::default() };
            good = ty.is_some() && self.ok(vk!(self.t, vkAllocateMemory(self.dev, &ai, null(), &mut b.m)), "vkAllocateMemory");
        }
        if good {
            let mut map = null_mut();
            good = self.ok(vk!(self.t, vkBindBufferMemory(self.dev, b.b, b.m, 0)), "vkBindBufferMemory") && self.ok(vk!(self.t, vkMapMemory(self.dev, b.m, 0, VK_WHOLE_SIZE, 0, &mut map)), "vkMapMemory");
            b.map = map.cast();
        }
        if !good || b.map.is_null() {
            b.map = null_mut(); // (nothing was mapped, or the memory is not ours to unmap)
            self.destroy(Retired::Buf(b));
            return None;
        }
        Some(self.bufs.put(b))
    }

    pub fn buffer_size(&self, id: BufId) -> u64 {
        self.bufs.get(id).map_or(0, |b| b.size)
    }

    /// Copies `data` into the buffer at `offset`. False, and nothing written, when it does
    /// not fit.
    pub fn write_buffer(&mut self, id: BufId, offset: u64, data: &[u8]) -> bool {
        let Some(b) = self.bufs.get(id) else { return false };
        if offset.checked_add(data.len() as u64).is_none_or(|end| end > b.size) {
            return false;
        }
        // (the mapping is `size` bytes, live while the buffer is; the range was checked)
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), b.map.add(offset as usize), data.len()) };
        true
    }

    /// Zeroes `len` bytes at `offset`.
    pub fn zero_buffer(&mut self, id: BufId, offset: u64, len: u64) -> bool {
        let Some(b) = self.bufs.get(id) else { return false };
        if offset.checked_add(len).is_none_or(|end| end > b.size) {
            return false;
        }
        unsafe { core::ptr::write_bytes(b.map.add(offset as usize), 0, len as usize) };
        true
    }

    /// Copies the buffer's first bytes out into `out`.
    pub fn read_buffer(&self, id: BufId, out: &mut [u8]) -> bool {
        let Some(b) = self.bufs.get(id) else { return false };
        if out.len() as u64 > b.size {
            return false;
        }
        unsafe { core::ptr::copy_nonoverlapping(b.map, out.as_mut_ptr(), out.len()) };
        true
    }

    /// Lets go of a buffer: gone for the caller now, destroyed once no frame can use it.
    pub fn free_buffer(&mut self, id: BufId) {
        if let Some(b) = self.bufs.take(id) {
            self.retire(Retired::Buf(b));
        }
    }

    /// The same at once, not when the frame slot comes round again: only for a buffer
    /// nothing submitted still reads (one run_uploads_now() staged from, once it has
    /// answered true: it waits for the queue).
    pub fn free_buffer_now(&mut self, id: BufId) {
        if let Some(b) = self.bufs.take(id) {
            self.destroy(Retired::Buf(b));
        }
    }

    /// An image of w x h for `usage`; `levels` matters for the two `*Mips` kinds only.
    pub fn create_image(&mut self, w: i32, h: i32, usage: ImageUse) -> Option<ImageId> {
        if w <= 0 || h <= 0 {
            self.refuse("an image of no size");
            return None;
        }
        let (sampled, src, dst, att) = (VK_IMAGE_USAGE_SAMPLED_BIT, VK_IMAGE_USAGE_TRANSFER_SRC_BIT, VK_IMAGE_USAGE_TRANSFER_DST_BIT, VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT);
        let (fmt, bits, levels, aspect) = match usage {
            ImageUse::Texture => (VK_FORMAT_R8G8B8A8_UNORM, sampled | dst, 1, VK_IMAGE_ASPECT_COLOR_BIT),
            ImageUse::TextureR8 => (VK_FORMAT_R8_UNORM, sampled | dst, 1, VK_IMAGE_ASPECT_COLOR_BIT),
            ImageUse::TextureMips => (VK_FORMAT_R8G8B8A8_UNORM, sampled | src | dst, mip_levels(w, h), VK_IMAGE_ASPECT_COLOR_BIT),
            ImageUse::Target => (self.color, att | sampled | src, 1, VK_IMAGE_ASPECT_COLOR_BIT),
            ImageUse::TargetMips => (self.color, sampled | src | dst, mip_levels(w, h), VK_IMAGE_ASPECT_COLOR_BIT),
            ImageUse::Backdrop => (self.color, sampled | dst, 1, VK_IMAGE_ASPECT_COLOR_BIT),
            ImageUse::Screen => (self.color, att | src, 1, VK_IMAGE_ASPECT_COLOR_BIT),
            ImageUse::Stencil => {
                if !self.stencil_pass() {
                    return None;
                }
                let aspect = if self.stencil_fmt == VK_FORMAT_S8_UINT { VK_IMAGE_ASPECT_STENCIL_BIT } else { VK_IMAGE_ASPECT_DEPTH_BIT | VK_IMAGE_ASPECT_STENCIL_BIT };
                (self.stencil_fmt, VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT, 1, aspect)
            }
        };
        let mut t = Image { img: 0, mem: 0, view: 0, w, h, levels, format: fmt, owned: true };
        let ii = VkImageCreateInfo {
            sType: VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
            imageType: VK_IMAGE_TYPE_2D,
            format: fmt,
            extent: VkExtent3D { width: w as u32, height: h as u32, depth: 1 },
            mipLevels: levels,
            arrayLayers: 1,
            samples: VK_SAMPLE_COUNT_1_BIT,
            tiling: VK_IMAGE_TILING_OPTIMAL,
            usage: bits,
            sharingMode: VK_SHARING_MODE_EXCLUSIVE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            ..Default::default()
        };
        let mut good = self.ok(vk!(self.t, vkCreateImage(self.dev, &ii, null(), &mut t.img)), "vkCreateImage");
        if good {
            let mut mr = VkMemoryRequirements::default();
            vk!(self.t, vkGetImageMemoryRequirements(self.dev, t.img, &mut mr));
            let ty = self.find_memory(mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT).or_else(|| self.find_memory(mr.memoryTypeBits, 0));
            let ai = VkMemoryAllocateInfo { sType: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, allocationSize: mr.size, memoryTypeIndex: ty.unwrap_or(0), ..Default::default() };
            good = ty.is_some() && self.ok(vk!(self.t, vkAllocateMemory(self.dev, &ai, null(), &mut t.mem)), "vkAllocateMemory") && self.ok(vk!(self.t, vkBindImageMemory(self.dev, t.img, t.mem, 0)), "vkBindImageMemory");
        }
        if good {
            let mut vi = VkImageViewCreateInfo {
                sType: VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO,
                image: t.img,
                viewType: VK_IMAGE_VIEW_TYPE_2D,
                format: fmt,
                subresourceRange: VkImageSubresourceRange { aspectMask: aspect, baseMipLevel: 0, levelCount: levels, baseArrayLayer: 0, layerCount: 1 },
                ..Default::default()
            };
            if usage == ImageUse::TextureR8 {
                // one channel, read as white with that channel as the alpha --
                // premultiplied, (r, r, r, r) -- so a glyph and a filled rectangle share a
                // draw call (the GL backend's texture swizzle)
                vi.components = VkComponentMapping { r: VK_COMPONENT_SWIZZLE_R, g: VK_COMPONENT_SWIZZLE_R, b: VK_COMPONENT_SWIZZLE_R, a: VK_COMPONENT_SWIZZLE_R };
            }
            good = self.ok(vk!(self.t, vkCreateImageView(self.dev, &vi, null(), &mut t.view)), "vkCreateImageView");
        }
        if !good {
            self.destroy(Retired::Image(t));
            return None;
        }
        Some(self.images.put(t))
    }

    /// An image's width, height and mip levels; None for an id that is no image's.
    pub fn image_size(&self, id: ImageId) -> Option<(i32, i32, u32)> {
        self.images.get(id).map(|t| (t.w, t.h, t.levels))
    }

    pub fn free_image(&mut self, id: ImageId) {
        if let Some(t) = self.images.take(id) {
            self.retire(Retired::Image(t));
        }
    }

    /// A framebuffer for `pass` (`Layer`, `Present`, `Xfer` or `Stencil`) over `color`,
    /// and over `stencil` for the stencil pass.
    pub fn create_framebuffer(&mut self, pass: Pass, color: ImageId, stencil: Option<ImageId>) -> Option<FbId> {
        let pass = pass.base();
        let (Some(c), s) = (self.images.get(color), stencil.and_then(|s| self.images.get(s))) else {
            self.refuse("a framebuffer over no image");
            return None;
        };
        if (pass == Pass::Stencil) != s.is_some() || s.is_some_and(|s| s.format != self.stencil_fmt || s.w != c.w || s.h != c.h) || c.format != self.color || self.rp[pass as usize] == 0 {
            self.refuse("a framebuffer that does not fit its pass");
            return None;
        }
        let views = [c.view, s.map_or(0, |s| s.view)];
        let (w, h) = (c.w, c.h);
        let fi = VkFramebufferCreateInfo {
            sType: VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO,
            renderPass: self.rp[pass as usize],
            attachmentCount: if s.is_some() { 2 } else { 1 },
            pAttachments: views.as_ptr(),
            width: w as u32,
            height: h as u32,
            layers: 1,
            ..Default::default()
        };
        let mut fb = 0;
        if !self.ok(vk!(self.t, vkCreateFramebuffer(self.dev, &fi, null(), &mut fb)), "vkCreateFramebuffer") {
            return None;
        }
        Some(self.fbs.put(Fb { fb, stencil: pass == Pass::Stencil, w, h }))
    }

    pub fn free_framebuffer(&mut self, id: FbId) {
        if let Some(f) = self.fbs.take(id) {
            self.retire(Retired::Fb(f.fb));
        }
    }

    // ---- descriptors ----

    fn make_sampler(&mut self, s: Smp) -> bool {
        if self.samplers[s as usize] != 0 {
            return true;
        }
        let (filter, mip, max_lod) = match s {
            Smp::Linear => (VK_FILTER_LINEAR, VK_SAMPLER_MIPMAP_MODE_NEAREST, 0.25),
            Smp::Nearest => (VK_FILTER_NEAREST, VK_SAMPLER_MIPMAP_MODE_NEAREST, 0.25),
            Smp::Mipmap => (VK_FILTER_LINEAR, VK_SAMPLER_MIPMAP_MODE_LINEAR, 1000.0),
        };
        let si = VkSamplerCreateInfo {
            sType: VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO,
            magFilter: filter,
            minFilter: filter,
            mipmapMode: mip,
            addressModeU: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
            addressModeV: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
            addressModeW: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
            maxLod: max_lod,
            ..Default::default()
        };
        let mut smp = 0;
        let good = self.ok(vk!(self.t, vkCreateSampler(self.dev, &si, null(), &mut smp)), "vkCreateSampler");
        self.samplers[s as usize] = smp;
        good
    }

    /// The sampler asked for, or the linear one where it cannot be made.
    fn sampler(&mut self, s: Smp) -> u64 {
        if self.make_sampler(s) { self.samplers[s as usize] } else { self.samplers[Smp::Linear as usize] }
    }

    /// A descriptor set, unwritten: a freed one rewritten, or a new one from the pools.
    pub fn alloc_set(&mut self) -> Option<SetId> {
        if let Some(s) = self.free_sets.pop() {
            return Some(self.sets.put(s));
        }
        for pass in 0..2 {
            if self.pools.is_empty() || self.pool_used >= 1024 || pass == 1 {
                let sizes = [VkDescriptorPoolSize { r#type: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, descriptorCount: 4096 }, VkDescriptorPoolSize { r#type: VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC, descriptorCount: 2048 }];
                let pi = VkDescriptorPoolCreateInfo { sType: VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, flags: VK_DESCRIPTOR_POOL_CREATE_FREE_DESCRIPTOR_SET_BIT, maxSets: 1024, poolSizeCount: 2, pPoolSizes: sizes.as_ptr(), ..Default::default() };
                let mut p = 0;
                if !self.ok(vk!(self.t, vkCreateDescriptorPool(self.dev, &pi, null(), &mut p)), "vkCreateDescriptorPool") {
                    return None;
                }
                self.pools.push(p);
                self.pool_used = 0;
            }
            let pool = self.pools[self.pools.len() - 1];
            let ai = VkDescriptorSetAllocateInfo { sType: VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, descriptorPool: pool, descriptorSetCount: 1, pSetLayouts: &self.dsl, ..Default::default() };
            let mut set = 0;
            if vk!(self.t, vkAllocateDescriptorSets(self.dev, &ai, &mut set)) == VK_SUCCESS {
                self.pool_used += 1;
                return Some(self.sets.put(RawSet { set }));
            }
            self.pool_used = 1024; // full: the next pass makes another pool
        }
        None
    }

    /// Writes a set's first three bindings: `image` with `smp`, and `ubo` twice (the
    /// fragment block and the vertex block, their offsets given at each bind).
    pub fn fill_set(&mut self, set: SetId, image: ImageId, smp: Smp, ubo: BufId, block: u64) -> bool {
        let smp = self.sampler(smp);
        let (Some(s), Some(t), Some(u)) = (self.sets.get(set), self.images.get(image), self.bufs.get(ubo)) else { return false };
        if block == 0 || block > u.size {
            return false;
        }
        let ii = VkDescriptorImageInfo { sampler: smp, imageView: t.view, imageLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL };
        let bi = VkDescriptorBufferInfo { buffer: u.b, offset: 0, range: block };
        let w = |binding: u32, ty: u32| VkWriteDescriptorSet { sType: VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, dstSet: s.set, dstBinding: binding, descriptorCount: 1, descriptorType: ty, pImageInfo: &ii, pBufferInfo: &bi, ..Default::default() };
        let writes = [w(0, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER), w(1, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC), w(2, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC)];
        vk!(self.t, vkUpdateDescriptorSets(self.dev, 3, writes.as_ptr(), 0, null()));
        true
    }

    /// Writes one of a set's further textures (binding 3, 4 or 5), sampled linearly.
    pub fn write_set_image(&mut self, set: SetId, binding: u32, image: ImageId) -> bool {
        let smp = self.sampler(Smp::Linear);
        let (Some(s), Some(t)) = (self.sets.get(set), self.images.get(image)) else { return false };
        if !(3..=5).contains(&binding) {
            return false;
        }
        let ii = VkDescriptorImageInfo { sampler: smp, imageView: t.view, imageLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL };
        let w = VkWriteDescriptorSet { sType: VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, dstSet: s.set, dstBinding: binding, descriptorCount: 1, descriptorType: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, pImageInfo: &ii, ..Default::default() };
        vk!(self.t, vkUpdateDescriptorSets(self.dev, 1, &w, 0, null()));
        true
    }

    /// Lets go of a set: it is rewritten for something else once no frame can be using it.
    pub fn free_set(&mut self, id: SetId) {
        if let Some(s) = self.sets.take(id) {
            self.retire(Retired::Set(s));
        }
    }

    // ---- shaders and pipelines ----

    pub fn create_module(&mut self, words: &[u32]) -> Option<ModuleId> {
        if words.is_empty() {
            self.refuse("a shader of no words");
            return None;
        }
        let si = VkShaderModuleCreateInfo { sType: VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, codeSize: words.len() * 4, pCode: words.as_ptr(), ..Default::default() };
        let mut m = 0;
        if !self.ok(vk!(self.t, vkCreateShaderModule(self.dev, &si, null(), &mut m)), "vkCreateShaderModule") {
            return None;
        }
        Some(self.modules.put(m))
    }

    pub fn free_module(&mut self, id: ModuleId) {
        if let Some(m) = self.modules.take(id) {
            self.retire(Retired::Module(m));
        }
    }

    /// A pipeline over the one vertex format (20 bytes: two floats, two floats, four
    /// bytes), for a layer's pass or -- with a stencil state -- the stencil pass.
    pub fn create_pipeline(&mut self, d: &PipeDesc) -> Option<PipeId> {
        let (Some(&vert), Some(&frag)) = (self.modules.get(d.vert), self.modules.get(d.frag)) else {
            self.refuse("a pipeline with no shader");
            return None;
        };
        if d.stencil.is_some() && !self.stencil_pass() {
            return None;
        }
        let stage = |stage: u32, module: u64| VkPipelineShaderStageCreateInfo { sType: VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, stage, module, pName: c"main".as_ptr(), ..Default::default() };
        let st = [stage(VK_SHADER_STAGE_VERTEX_BIT, vert), stage(VK_SHADER_STAGE_FRAGMENT_BIT, frag)];
        let bind = VkVertexInputBindingDescription { binding: 0, stride: 20, inputRate: VK_VERTEX_INPUT_RATE_VERTEX };
        let attr = [
            VkVertexInputAttributeDescription { location: 0, binding: 0, format: VK_FORMAT_R32G32_SFLOAT, offset: 0 },
            VkVertexInputAttributeDescription { location: 1, binding: 0, format: VK_FORMAT_R32G32_SFLOAT, offset: 8 },
            VkVertexInputAttributeDescription { location: 2, binding: 0, format: VK_FORMAT_R8G8B8A8_UNORM, offset: 16 },
        ];
        let vin = VkPipelineVertexInputStateCreateInfo {
            sType: VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO,
            vertexBindingDescriptionCount: 1,
            pVertexBindingDescriptions: &bind,
            vertexAttributeDescriptionCount: 3,
            pVertexAttributeDescriptions: attr.as_ptr(),
            ..Default::default()
        };
        let ia = VkPipelineInputAssemblyStateCreateInfo { sType: VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, topology: VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST, ..Default::default() };
        let vp = VkPipelineViewportStateCreateInfo { sType: VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, viewportCount: 1, scissorCount: 1, ..Default::default() };
        let rs = VkPipelineRasterizationStateCreateInfo { sType: VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, polygonMode: VK_POLYGON_MODE_FILL, cullMode: VK_CULL_MODE_NONE, frontFace: VK_FRONT_FACE_COUNTER_CLOCKWISE, lineWidth: 1.0, ..Default::default() };
        let ms = VkPipelineMultisampleStateCreateInfo { sType: VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, rasterizationSamples: VK_SAMPLE_COUNT_1_BIT, ..Default::default() };
        let f = |k: Factor| match k {
            Factor::Zero => VK_BLEND_FACTOR_ZERO,
            Factor::One => VK_BLEND_FACTOR_ONE,
            Factor::SrcAlpha => VK_BLEND_FACTOR_SRC_ALPHA,
            Factor::OneMinusSrcAlpha => VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA,
            Factor::DstAlpha => VK_BLEND_FACTOR_DST_ALPHA,
            Factor::OneMinusDstAlpha => VK_BLEND_FACTOR_ONE_MINUS_DST_ALPHA,
            Factor::DstColor => VK_BLEND_FACTOR_DST_COLOR,
            Factor::OneMinusSrcColor => VK_BLEND_FACTOR_ONE_MINUS_SRC_COLOR,
        };
        let ba = VkPipelineColorBlendAttachmentState {
            blendEnable: if d.blend { VK_TRUE } else { VK_FALSE },
            srcColorBlendFactor: f(d.src_color),
            dstColorBlendFactor: f(d.dst_color),
            colorBlendOp: if d.color_max { VK_BLEND_OP_MAX } else { VK_BLEND_OP_ADD },
            srcAlphaBlendFactor: f(d.src_alpha),
            dstAlphaBlendFactor: f(d.dst_alpha),
            alphaBlendOp: VK_BLEND_OP_ADD,
            colorWriteMask: if d.write_color { VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT } else { 0 },
        };
        let face = |s: &StencilFace| {
            let op = |o: StencilOp| match o {
                StencilOp::Keep => VK_STENCIL_OP_KEEP,
                StencilOp::Zero => VK_STENCIL_OP_ZERO,
                StencilOp::Invert => VK_STENCIL_OP_INVERT,
                StencilOp::IncrementWrap => VK_STENCIL_OP_INCREMENT_AND_WRAP,
                StencilOp::DecrementWrap => VK_STENCIL_OP_DECREMENT_AND_WRAP,
            };
            let cmp = match s.compare {
                Compare::Always => VK_COMPARE_OP_ALWAYS,
                Compare::Equal => VK_COMPARE_OP_EQUAL,
                Compare::NotEqual => VK_COMPARE_OP_NOT_EQUAL,
            };
            VkStencilOpState { failOp: op(s.fail), passOp: op(s.pass), depthFailOp: VK_STENCIL_OP_KEEP, compareOp: cmp, compareMask: s.compare_mask, writeMask: s.write_mask, reference: 0 }
        };
        let mut dss = VkPipelineDepthStencilStateCreateInfo { sType: VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO, ..Default::default() };
        if let Some(s) = &d.stencil {
            dss.stencilTestEnable = if s.test { VK_TRUE } else { VK_FALSE };
            dss.front = face(&s.front);
            dss.back = face(&s.back);
        }
        let cb = VkPipelineColorBlendStateCreateInfo { sType: VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, attachmentCount: 1, pAttachments: &ba, ..Default::default() };
        let dynamic = [VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR];
        let ds = VkPipelineDynamicStateCreateInfo { sType: VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, dynamicStateCount: 2, pDynamicStates: dynamic.as_ptr(), ..Default::default() };
        let pi = VkGraphicsPipelineCreateInfo {
            sType: VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO,
            stageCount: 2,
            pStages: st.as_ptr(),
            pVertexInputState: &vin,
            pInputAssemblyState: &ia,
            pViewportState: &vp,
            pRasterizationState: &rs,
            pMultisampleState: &ms,
            pDepthStencilState: if d.stencil.is_some() { &dss } else { null() },
            pColorBlendState: &cb,
            pDynamicState: &ds,
            layout: self.pl,
            // (the layer's is compatible with the other two: same format, same sample count)
            renderPass: self.rp[if d.stencil.is_some() { Pass::Stencil as usize } else { Pass::Layer as usize }],
            subpass: 0,
            ..Default::default()
        };
        let mut p = 0;
        if !self.ok(vk!(self.t, vkCreateGraphicsPipelines(self.dev, 0, 1, &pi, null(), &mut p)), "vkCreateGraphicsPipelines") {
            return None;
        }
        Some(self.pipes.put(Pipe { p, stencil: d.stencil.is_some() }))
    }

    pub fn free_pipeline(&mut self, id: PipeId) {
        if let Some(p) = self.pipes.take(id) {
            self.retire(Retired::Pipe(p.p));
        }
    }

    // ---- render passes ----

    fn make_rp(&mut self, final_layout: u32, load: bool) -> u64 {
        let a = VkAttachmentDescription {
            format: self.color,
            samples: VK_SAMPLE_COUNT_1_BIT,
            loadOp: if load { VK_ATTACHMENT_LOAD_OP_LOAD } else { VK_ATTACHMENT_LOAD_OP_CLEAR },
            storeOp: VK_ATTACHMENT_STORE_OP_STORE,
            stencilLoadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
            initialLayout: if load { VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL } else { VK_IMAGE_LAYOUT_UNDEFINED },
            finalLayout: final_layout,
            ..Default::default()
        };
        let color = VkAttachmentReference { attachment: 0, layout: VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL };
        let sub = VkSubpassDescription { pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS, colorAttachmentCount: 1, pColorAttachments: &color, ..Default::default() };
        let dep = Gpu::dependencies(0, 0);
        let ri = VkRenderPassCreateInfo { sType: VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO, attachmentCount: 1, pAttachments: &a, subpassCount: 1, pSubpasses: &sub, dependencyCount: 2, pDependencies: dep.as_ptr(), ..Default::default() };
        let mut rp = 0;
        self.ok(vk!(self.t, vkCreateRenderPass(self.dev, &ri, null(), &mut rp)), "vkCreateRenderPass");
        rp
    }

    /// A pass's two dependencies: after whatever used the image before, and before whatever
    /// reads it next; `tests` and `stencil_write` add the stencil's stages and accesses.
    fn dependencies(tests: u32, stencil_access: u32) -> [VkSubpassDependency; 2] {
        [
            VkSubpassDependency {
                srcSubpass: VK_SUBPASS_EXTERNAL,
                dstSubpass: 0,
                srcStageMask: OUTPUT | FRAG | XFER | tests,
                dstStageMask: OUTPUT | tests,
                srcAccessMask: VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_TRANSFER_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT | (stencil_access & VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT),
                dstAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT | stencil_access,
                dependencyFlags: 0,
            },
            VkSubpassDependency {
                srcSubpass: 0,
                dstSubpass: VK_SUBPASS_EXTERNAL,
                srcStageMask: OUTPUT,
                dstStageMask: FRAG | XFER | VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT,
                srcAccessMask: VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
                dstAccessMask: VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_TRANSFER_READ_BIT,
                dependencyFlags: 0,
            },
        ]
    }

    /// The stencil pass: a layer's colour, as the layer pass has it, and a stencil cleared
    /// to 0 and not kept. Made, with its format, the first time one is needed; false where
    /// the device has no stencil format to draw with.
    pub fn stencil_pass(&mut self) -> bool {
        if self.rp[Pass::Stencil as usize] != 0 {
            return true;
        }
        if self.stencil_tried {
            return false;
        }
        self.stencil_tried = true;
        for f in [VK_FORMAT_S8_UINT, VK_FORMAT_D24_UNORM_S8_UINT, VK_FORMAT_D32_SFLOAT_S8_UINT] {
            let mut fp = VkFormatProperties::default();
            vk!(self.t, vkGetPhysicalDeviceFormatProperties(self.pd, f, &mut fp));
            if fp.optimalTilingFeatures & VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT != 0 {
                self.stencil_fmt = f;
                break;
            }
        }
        if self.stencil_fmt == VK_FORMAT_UNDEFINED {
            self.refuse("layer stencil: no stencil format");
            return false;
        }
        let a = [
            VkAttachmentDescription {
                format: self.color,
                samples: VK_SAMPLE_COUNT_1_BIT,
                loadOp: VK_ATTACHMENT_LOAD_OP_CLEAR,
                storeOp: VK_ATTACHMENT_STORE_OP_STORE,
                stencilLoadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
                stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
                initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
                finalLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
                ..Default::default()
            },
            VkAttachmentDescription {
                format: self.stencil_fmt,
                samples: VK_SAMPLE_COUNT_1_BIT,
                loadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
                storeOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
                stencilLoadOp: VK_ATTACHMENT_LOAD_OP_CLEAR,
                stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
                initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
                finalLayout: VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
                ..Default::default()
            },
        ];
        let color = VkAttachmentReference { attachment: 0, layout: VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL };
        let stencil = VkAttachmentReference { attachment: 1, layout: VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL };
        let sub = VkSubpassDescription { pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS, colorAttachmentCount: 1, pColorAttachments: &color, pDepthStencilAttachment: &stencil, ..Default::default() };
        // the layer pass's, and the stencil's tests and writes ordered after whatever used
        // the image before
        let dep = Gpu::dependencies(VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT | VK_PIPELINE_STAGE_LATE_FRAGMENT_TESTS_BIT, VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_READ_BIT | VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT);
        let ri = VkRenderPassCreateInfo { sType: VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO, attachmentCount: 2, pAttachments: a.as_ptr(), subpassCount: 1, pSubpasses: &sub, dependencyCount: 2, pDependencies: dep.as_ptr(), ..Default::default() };
        let mut rp = 0;
        let good = self.ok(vk!(self.t, vkCreateRenderPass(self.dev, &ri, null(), &mut rp)), "stencil render pass");
        self.rp[Pass::Stencil as usize] = rp;
        good
    }

    // ---- recording ----

    /// Starts a recording: the other frame's things in (two are in flight at a time), its
    /// fence waited for, what was retired with it let go, and its command buffer opened.
    /// False when the device is lost or the buffer would not open.
    pub fn begin_recording(&mut self) -> bool {
        self.slot = 1 - self.slot;
        self.rec = Rec::default();
        if self.slots[self.slot].fence_pending {
            let r = vk!(self.t, vkWaitForFences(self.dev, 1, &self.slots[self.slot].fence, VK_TRUE, u64::MAX));
            self.slots[self.slot].fence_pending = false;
            if r == VK_ERROR_DEVICE_LOST {
                return false;
            }
        }
        for r in core::mem::take(&mut self.slots[self.slot].retired) {
            self.destroy(r);
        }
        vk!(self.t, vkResetFences(self.dev, 1, &self.slots[self.slot].fence));
        vk!(self.t, vkResetCommandBuffer(self.cmd(), 0));
        let bi = VkCommandBufferBeginInfo { sType: VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..Default::default() };
        self.rec.open = self.ok(vk!(self.t, vkBeginCommandBuffer(self.cmd(), &bi)), "vkBeginCommandBuffer");
        self.rec.open
    }

    /// Whether a recording is open.
    pub fn recording(&self) -> bool {
        self.rec.open
    }

    /// Ends a recording without submitting it: the frame is skipped.
    pub fn abandon_recording(&mut self) {
        if self.rec.open {
            self.end_pass();
            vk!(self.t, vkEndCommandBuffer(self.cmd()));
            self.rec = Rec::default();
            self.slots[self.slot].fence_pending = false;
        }
    }

    /// Opens a pass into `fb`: cleared to `clear` (and the stencil to 0), or with what is
    /// there for a `*Load` pass; the viewport and the scissor are the whole target.
    pub fn begin_pass(&mut self, fb: FbId, pass: Pass, clear: [f32; 4]) -> bool {
        let Some(f) = self.fbs.get(fb) else { return false };
        if !self.rec.open || self.rec.pass.is_some() || f.stencil != (pass == Pass::Stencil) || self.rp[pass as usize] == 0 {
            return false;
        }
        let (w, h, stencil, raw_fb) = (f.w, f.h, f.stencil, f.fb);
        let cv = [VkClearValue { color: VkClearColorValue { float32: clear } }, VkClearValue { depthStencil: VkClearDepthStencilValue { depth: 1.0, stencil: 0 } }];
        let area = VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent: VkExtent2D { width: w as u32, height: h as u32 } };
        let bi = VkRenderPassBeginInfo { sType: VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, renderPass: self.rp[pass as usize], framebuffer: raw_fb, renderArea: area, clearValueCount: if stencil { 2 } else { 1 }, pClearValues: cv.as_ptr(), ..Default::default() };
        vk!(self.t, vkCmdBeginRenderPass(self.cmd(), &bi, VK_SUBPASS_CONTENTS_INLINE));
        let vp = VkViewport { x: 0.0, y: 0.0, width: w as f32, height: h as f32, minDepth: 0.0, maxDepth: 1.0 };
        vk!(self.t, vkCmdSetViewport(self.cmd(), 0, 1, &vp));
        vk!(self.t, vkCmdSetScissor(self.cmd(), 0, 1, &area));
        self.rec.pass = Some(OpenPass { stencil, w, h });
        self.rec.pipe = false;
        true
    }

    pub fn in_pass(&self) -> bool {
        self.rec.pass.is_some()
    }

    pub fn end_pass(&mut self) {
        if self.rec.pass.take().is_some() {
            vk!(self.t, vkCmdEndRenderPass(self.cmd()));
        }
    }

    /// The scissor, which may not leave the target: false (and unchanged) when it would.
    pub fn set_scissor(&mut self, x: i32, y: i32, w: i32, h: i32) -> bool {
        let Some(p) = self.rec.pass else { return false };
        if x < 0 || y < 0 || w <= 0 || h <= 0 || x.checked_add(w).is_none_or(|e| e > p.w) || y.checked_add(h).is_none_or(|e| e > p.h) {
            return false;
        }
        let sc = VkRect2D { offset: VkOffset2D { x, y }, extent: VkExtent2D { width: w as u32, height: h as u32 } };
        vk!(self.t, vkCmdSetScissor(self.cmd(), 0, 1, &sc));
        true
    }

    /// Binds a pipeline made for the kind of pass that is open.
    pub fn bind_pipeline(&mut self, id: PipeId) -> bool {
        let (Some(pass), Some(p)) = (self.rec.pass, self.pipes.get(id)) else { return false };
        if p.stencil != pass.stencil {
            return false;
        }
        vk!(self.t, vkCmdBindPipeline(self.cmd(), VK_PIPELINE_BIND_POINT_GRAPHICS, p.p));
        self.rec.pipe = true;
        true
    }

    /// Binds a set with the fragment block's and the vertex block's offsets into `ubo`,
    /// the buffer it was filled with; `block` is the range it was filled with.
    pub fn bind_set(&mut self, set: SetId, ubo: BufId, block: u64, offsets: [u32; 2]) -> bool {
        let (Some(s), Some(u)) = (self.sets.get(set), self.bufs.get(ubo)) else { return false };
        if self.rec.pass.is_none() || offsets.iter().any(|&o| (o as u64).checked_add(block).is_none_or(|e| e > u.size)) {
            return false;
        }
        vk!(self.t, vkCmdBindDescriptorSets(self.cmd(), VK_PIPELINE_BIND_POINT_GRAPHICS, self.pl, 0, 1, &s.set, 2, offsets.as_ptr()));
        self.rec.set = true;
        true
    }

    pub fn bind_vertex_buffer(&mut self, id: BufId, offset: u64) -> bool {
        let Some(b) = self.bufs.get(id) else { return false };
        if self.rec.pass.is_none() || offset > b.size {
            return false;
        }
        vk!(self.t, vkCmdBindVertexBuffers(self.cmd(), 0, 1, &b.b, &offset));
        self.rec.vbytes = Some(b.size - offset);
        true
    }

    /// 32-bit indices.
    pub fn bind_index_buffer(&mut self, id: BufId) -> bool {
        let Some(b) = self.bufs.get(id) else { return false };
        if self.rec.pass.is_none() {
            return false;
        }
        vk!(self.t, vkCmdBindIndexBuffer(self.cmd(), b.b, 0, VK_INDEX_TYPE_UINT32));
        self.rec.ibytes = Some(b.size);
        true
    }

    fn can_draw(&self) -> bool {
        self.rec.pass.is_some() && self.rec.pipe && self.rec.set && self.rec.vbytes.is_some()
    }

    /// `count` indices from `first`: refused unless they lie inside the bound index buffer.
    pub fn draw_indexed(&mut self, count: u32, first: u32) -> bool {
        let inside = self.rec.ibytes.is_some_and(|n| (first as u64 + count as u64) * 4 <= n);
        if !self.can_draw() || !inside {
            return false;
        }
        vk!(self.t, vkCmdDrawIndexed(self.cmd(), count, 1, first, 0, 0));
        true
    }

    /// `count` vertices from the bound buffer's offset: refused unless they lie inside it.
    pub fn draw(&mut self, count: u32) -> bool {
        let inside = self.rec.vbytes.is_some_and(|n| count as u64 * 20 <= n);
        if !self.can_draw() || !inside {
            return false;
        }
        vk!(self.t, vkCmdDraw(self.cmd(), count, 1, 0, 0));
        true
    }

    /// Clears a rectangle of the open pass's colour.
    pub fn clear_rect(&mut self, color: [f32; 4], x: i32, y: i32, w: i32, h: i32) -> bool {
        let Some(p) = self.rec.pass else { return false };
        if x < 0 || y < 0 || w <= 0 || h <= 0 || x.checked_add(w).is_none_or(|e| e > p.w) || y.checked_add(h).is_none_or(|e| e > p.h) {
            return false;
        }
        let ca = VkClearAttachment { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, colorAttachment: 0, clearValue: VkClearValue { color: VkClearColorValue { float32: color } } };
        let cr = VkClearRect { rect: VkRect2D { offset: VkOffset2D { x, y }, extent: VkExtent2D { width: w as u32, height: h as u32 } }, baseArrayLayer: 0, layerCount: 1 };
        vk!(self.t, vkCmdClearAttachments(self.cmd(), 1, &ca, 1, &cr));
        true
    }

    fn barrier(&self, cmd: *mut c_void, img: u64, base: u32, count: u32, from: u32, to: u32, src: u32, dst: u32, sa: u32, da: u32) {
        let b = VkImageMemoryBarrier {
            sType: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
            srcAccessMask: sa,
            dstAccessMask: da,
            oldLayout: from,
            newLayout: to,
            srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
            dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
            image: img,
            subresourceRange: VkImageSubresourceRange { baseMipLevel: base, levelCount: count, ..COLOR_RANGE },
            ..Default::default()
        };
        vk!(self.t, vkCmdPipelineBarrier(cmd, src, dst, 0, 0, null(), 0, null(), 1, &b));
    }

    fn upload_ok(&self, u: &Upload) -> Option<(u64, u64)> {
        let (t, s) = (self.images.get(u.image)?, self.bufs.get(u.stage)?);
        let bpp = if t.format == VK_FORMAT_R8_UNORM { 1 } else { 4 };
        let inside = u.x >= 0 && u.y >= 0 && u.w > 0 && u.h > 0 && u.x.checked_add(u.w).is_some_and(|e| e <= t.w) && u.y.checked_add(u.h).is_some_and(|e| e <= t.h);
        (inside && u.w as u64 * u.h as u64 * bpp <= s.size).then_some((s.b, t.img))
    }

    /// One upload into `cmd`: the layout goes undefined (or shader-read) -> transfer-dst
    /// -> shader-read. Previous reads are ordered before by the fragment-shader source
    /// stage; on the one queue that is enough.
    fn record_upload_into(&self, cmd: *mut c_void, u: &Upload, stage: u64, img: u64) {
        self.barrier(cmd, img, 0, 1, if u.fresh { VK_IMAGE_LAYOUT_UNDEFINED } else { VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL }, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT | FRAG, XFER, 0, VK_ACCESS_TRANSFER_WRITE_BIT);
        let region = VkBufferImageCopy { imageSubresource: COLOR_LAYER, imageOffset: VkOffset3D { x: u.x, y: u.y, z: 0 }, imageExtent: VkExtent3D { width: u.w as u32, height: u.h as u32, depth: 1 }, ..Default::default() };
        vk!(self.t, vkCmdCopyBufferToImage(cmd, stage, img, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &region));
        self.barrier(cmd, img, 0, 1, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, XFER, FRAG, VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT);
    }

    /// Records an upload at this point of the frame (outside a pass). False for one that
    /// does not fit its image or its staging buffer.
    pub fn record_upload(&mut self, u: &Upload) -> bool {
        let Some((stage, img)) = self.upload_ok(u) else { return false };
        if !self.rec.open || self.rec.pass.is_some() {
            return false;
        }
        self.record_upload_into(self.cmd(), u, stage, img);
        true
    }

    /// A command buffer of its own, run to completion at once: the frame's own work may
    /// still be running on the queue, and this starts after it.
    fn one_shot(&mut self, f: impl FnOnce(&Gpu, *mut c_void)) -> bool {
        vk!(self.t, vkQueueWaitIdle(self.q));
        let ai = VkCommandBufferAllocateInfo { sType: VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, commandPool: self.cpool, level: VK_COMMAND_BUFFER_LEVEL_PRIMARY, commandBufferCount: 1, ..Default::default() };
        let mut cmd = null_mut();
        if !self.ok(vk!(self.t, vkAllocateCommandBuffers(self.dev, &ai, &mut cmd)), "vkAllocateCommandBuffers") {
            return false;
        }
        let bi = VkCommandBufferBeginInfo { sType: VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..Default::default() };
        let mut good = self.ok(vk!(self.t, vkBeginCommandBuffer(cmd, &bi)), "vkBeginCommandBuffer");
        if good {
            f(self, cmd);
            good = self.ok(vk!(self.t, vkEndCommandBuffer(cmd)), "vkEndCommandBuffer");
        }
        if good {
            let si = VkSubmitInfo { sType: VK_STRUCTURE_TYPE_SUBMIT_INFO, commandBufferCount: 1, pCommandBuffers: &cmd, ..Default::default() };
            good = self.ok(vk!(self.t, vkQueueSubmit(self.q, 1, &si, 0)), "vkQueueSubmit") && self.ok(vk!(self.t, vkQueueWaitIdle(self.q)), "vkQueueWaitIdle");
        }
        vk!(self.t, vkFreeCommandBuffers(self.dev, self.cpool, 1, &cmd));
        good
    }

    /// Every upload given, run to completion now (those that do not fit are skipped): for
    /// pixels asked for while the frame's command buffer is taken, and for a texture that
    /// must exist before the next frame does.
    pub fn run_uploads_now(&mut self, uploads: &[Upload]) -> bool {
        let fit: Vec<(Upload, u64, u64)> = uploads.iter().filter_map(|u| self.upload_ok(u).map(|(s, i)| (*u, s, i))).collect();
        self.one_shot(|g, cmd| {
            for (u, stage, img) in &fit {
                g.record_upload_into(cmd, u, *stage, *img);
            }
        })
    }

    /// Copies level 0 of `from` (in shader-read) into level 0 of `to` -- a fresh image of
    /// the same size with a mip chain -- and makes the rest by halving, each level blitted
    /// from the one before; `from` ends as it began and `to` all in shader-read.
    fn record_mip_copy_into(&self, cmd: *mut c_void, from: u64, to: u64, w: i32, h: i32, levels: u32) {
        self.barrier(cmd, from, 0, 1, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, FRAG | OUTPUT, XFER, VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_TRANSFER_READ_BIT);
        self.barrier(cmd, to, 0, levels, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, XFER, 0, VK_ACCESS_TRANSFER_WRITE_BIT);
        let cp = VkImageCopy { srcSubresource: COLOR_LAYER, dstSubresource: COLOR_LAYER, extent: VkExtent3D { width: w as u32, height: h as u32, depth: 1 }, ..Default::default() };
        vk!(self.t, vkCmdCopyImage(cmd, from, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, to, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &cp));
        self.barrier(cmd, from, 0, 1, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, XFER, FRAG, VK_ACCESS_TRANSFER_READ_BIT, VK_ACCESS_SHADER_READ_BIT);
        let (mut mw, mut mh) = (w, h);
        for i in 1..levels {
            self.barrier(cmd, to, i - 1, 1, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, XFER, XFER, VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_TRANSFER_READ_BIT);
            let (nw, nh) = ((mw / 2).max(1), (mh / 2).max(1));
            let zero = VkOffset3D { x: 0, y: 0, z: 0 };
            let bl = VkImageBlit {
                srcSubresource: VkImageSubresourceLayers { mipLevel: i - 1, ..COLOR_LAYER },
                srcOffsets: [zero, VkOffset3D { x: mw, y: mh, z: 1 }],
                dstSubresource: VkImageSubresourceLayers { mipLevel: i, ..COLOR_LAYER },
                dstOffsets: [zero, VkOffset3D { x: nw, y: nh, z: 1 }],
            };
            vk!(self.t, vkCmdBlitImage(cmd, to, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, to, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &bl, VK_FILTER_LINEAR));
            self.barrier(cmd, to, i - 1, 1, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, XFER, FRAG, VK_ACCESS_TRANSFER_READ_BIT, VK_ACCESS_SHADER_READ_BIT);
            mw = nw;
            mh = nh;
        }
        self.barrier(cmd, to, levels - 1, 1, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, XFER, FRAG, VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT);
    }

    fn mip_pair(&self, from: ImageId, to: ImageId) -> Option<(u64, u64, i32, i32, u32)> {
        let (f, t) = (self.images.get(from)?, self.images.get(to)?);
        (from != to && f.w == t.w && f.h == t.h && f.format == t.format && t.levels == mip_levels(t.w, t.h)).then_some((f.img, t.img, f.w, f.h, t.levels))
    }

    /// The mip copy of `from` into `to` (a `*Mips` image of its size), in the frame,
    /// outside a pass.
    pub fn record_mip_copy(&mut self, from: ImageId, to: ImageId) -> bool {
        let Some((f, t, w, h, levels)) = self.mip_pair(from, to) else { return false };
        if !self.rec.open || self.rec.pass.is_some() {
            return false;
        }
        self.record_mip_copy_into(self.cmd(), f, t, w, h, levels);
        true
    }

    /// The same, run to completion now.
    pub fn run_mip_copy_now(&mut self, from: ImageId, to: ImageId) -> bool {
        let Some((f, t, w, h, levels)) = self.mip_pair(from, to) else { return false };
        self.one_shot(|g, cmd| g.record_mip_copy_into(cmd, f, t, w, h, levels))
    }

    /// Copies a rectangle of `src` -- the image a pass of kind `src_pass` has just been
    /// drawing into, that pass ended -- to the corner of `backdrop`, and leaves `src` an
    /// attachment again for a `*Load` pass to go on with. `fresh`: the backdrop has never
    /// been written.
    pub fn record_backdrop_copy(&mut self, src: ImageId, src_pass: Pass, backdrop: ImageId, fresh: bool, x: i32, y: i32, w: i32, h: i32) -> bool {
        let (Some(s), Some(b)) = (self.images.get(src), self.images.get(backdrop)) else { return false };
        let inside = x >= 0 && y >= 0 && w > 0 && h > 0 && x.checked_add(w).is_some_and(|e| e <= s.w) && y.checked_add(h).is_some_and(|e| e <= s.h) && w <= b.w && h <= b.h;
        if !self.rec.open || self.rec.pass.is_some() || !inside || src == backdrop || s.format != b.format {
            return false;
        }
        let (cmd, src_img, dst_img) = (self.cmd(), s.img, b.img);
        self.barrier(cmd, src_img, 0, 1, src_pass.final_layout(), VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, OUTPUT, XFER, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_TRANSFER_READ_BIT);
        self.barrier(cmd, dst_img, 0, 1, if fresh { VK_IMAGE_LAYOUT_UNDEFINED } else { VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL }, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, FRAG, XFER, VK_ACCESS_SHADER_READ_BIT, VK_ACCESS_TRANSFER_WRITE_BIT);
        let cp = VkImageCopy { srcSubresource: COLOR_LAYER, dstSubresource: COLOR_LAYER, srcOffset: VkOffset3D { x, y, z: 0 }, extent: VkExtent3D { width: w as u32, height: h as u32, depth: 1 }, ..Default::default() };
        vk!(self.t, vkCmdCopyImage(cmd, src_img, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, dst_img, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &cp));
        self.barrier(cmd, dst_img, 0, 1, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, XFER, FRAG, VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT);
        self.barrier(cmd, src_img, 0, 1, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, XFER, OUTPUT, VK_ACCESS_TRANSFER_READ_BIT, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT | VK_ACCESS_COLOR_ATTACHMENT_READ_BIT);
        true
    }

    /// Makes an image an `Xfer` pass left (the retained frame) an attachment again, for an
    /// `XferLoad` pass to draw over what it holds.
    pub fn record_reopen_xfer(&mut self, image: ImageId) -> bool {
        let Some(t) = self.images.get(image) else { return false };
        if !self.rec.open || self.rec.pass.is_some() {
            return false;
        }
        self.barrier(self.cmd(), t.img, 0, 1, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, XFER, OUTPUT, VK_ACCESS_TRANSFER_READ_BIT, VK_ACCESS_COLOR_ATTACHMENT_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT);
        true
    }

    /// Copies a rectangle of an image an `Xfer` pass left into a read-back buffer, four
    /// bytes a pixel, rows top first.
    pub fn record_read_back(&mut self, image: ImageId, out: BufId, x: i32, y: i32, w: i32, h: i32) -> bool {
        let (Some(t), Some(b)) = (self.images.get(image), self.bufs.get(out)) else { return false };
        let inside = x >= 0 && y >= 0 && w > 0 && h > 0 && x.checked_add(w).is_some_and(|e| e <= t.w) && y.checked_add(h).is_some_and(|e| e <= t.h);
        if !self.rec.open || self.rec.pass.is_some() || !inside || w as u64 * h as u64 * 4 > b.size {
            return false;
        }
        let r = VkBufferImageCopy { imageSubresource: COLOR_LAYER, imageOffset: VkOffset3D { x, y, z: 0 }, imageExtent: VkExtent3D { width: w as u32, height: h as u32, depth: 1 }, ..Default::default() };
        vk!(self.t, vkCmdCopyImageToBuffer(self.cmd(), t.img, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, b.b, 1, &r));
        true
    }

    /// Ends the recording and submits it. `present`: it drew into the swapchain image
    /// acquired for it, which waits to be acquired and signals when it is drawn.
    pub fn submit(&mut self, present: bool) -> Outcome {
        if !self.rec.open {
            return Outcome::Failed;
        }
        self.end_pass();
        self.rec = Rec::default();
        if !self.ok(vk!(self.t, vkEndCommandBuffer(self.cmd())), "vkEndCommandBuffer") {
            return Outcome::Failed;
        }
        let present = present && (self.swap_index as usize) < self.swap_done.len();
        let wait_stage = OUTPUT;
        let cmd = self.cmd();
        let slot = &self.slots[self.slot];
        let si = VkSubmitInfo {
            sType: VK_STRUCTURE_TYPE_SUBMIT_INFO,
            waitSemaphoreCount: present as u32,
            pWaitSemaphores: &slot.acquire,
            pWaitDstStageMask: &wait_stage,
            commandBufferCount: 1,
            pCommandBuffers: &cmd,
            signalSemaphoreCount: present as u32,
            pSignalSemaphores: if present { &self.swap_done[self.swap_index as usize] } else { null() },
            ..Default::default()
        };
        let r = vk!(self.t, vkQueueSubmit(self.q, 1, &si, slot.fence));
        self.slots[self.slot].fence_pending = r == VK_SUCCESS;
        if r == VK_ERROR_DEVICE_LOST {
            return Outcome::Lost;
        }
        if self.ok(r, "vkQueueSubmit") { Outcome::Done } else { Outcome::Failed }
    }

    /// Waits for the frame just submitted.
    pub fn wait_frame(&mut self) {
        if self.slots[self.slot].fence_pending {
            vk!(self.t, vkWaitForFences(self.dev, 1, &self.slots[self.slot].fence, VK_TRUE, u64::MAX));
            self.slots[self.slot].fence_pending = false;
        }
    }

    pub fn queue_wait_idle(&mut self) {
        vk!(self.t, vkQueueWaitIdle(self.q));
    }

    pub fn device_wait_idle(&mut self) {
        vk!(self.t, vkDeviceWaitIdle(self.dev));
    }

    // ---- the swapchain ----

    /// Whether this device presents to a window.
    pub fn has_surface(&self) -> bool {
        self.surface != 0
    }

    pub fn swap_size(&self) -> (i32, i32) {
        (self.swap_w, self.swap_h)
    }

    /// Whether there is a swapchain fit to draw into at w x h: one made when the host asked
    /// for that size. Not one *of* that size -- the surface decides its extent, and where it
    /// gives another (a window mid-resize, a compositor that scales) comparing the two made
    /// a swapchain again at every frame.
    pub fn swap_fits(&self, w: i32, h: i32) -> bool {
        self.swap != 0 && !self.swap_dirty && self.swap_asked == (w, h)
    }

    /// Whether the swapchain's images take a copy (the retained frame's way to the screen).
    pub fn swap_can_dst(&self) -> bool {
        self.swap_can_dst
    }

    /// The image acquired for this frame and its framebuffer (for `Pass::Present`).
    pub fn swap_target(&self) -> Option<(ImageId, FbId)> {
        Some((*self.swap_imgs.get(self.swap_index as usize)?, *self.swap_fbs.get(self.swap_index as usize)?))
    }

    fn drop_swap_views(&mut self) {
        for f in core::mem::take(&mut self.swap_fbs) {
            if let Some(f) = self.fbs.take(f) {
                vk!(self.t, vkDestroyFramebuffer(self.dev, f.fb, null()));
            }
        }
        for i in core::mem::take(&mut self.swap_imgs) {
            if let Some(i) = self.images.take(i) {
                vk!(self.t, vkDestroyImageView(self.dev, i.view, null()));
            }
        }
        for s in core::mem::take(&mut self.swap_done) {
            vk!(self.t, vkDestroySemaphore(self.dev, s, null()));
        }
    }

    /// Makes the swapchain (again) for a w x h window: FIFO, the device's colour format.
    pub fn make_swapchain(&mut self, w: i32, h: i32) -> bool {
        if self.surface == 0 {
            return false;
        }
        vk!(self.t, vkDeviceWaitIdle(self.dev));
        let mut caps = VkSurfaceCapabilitiesKHR::default();
        if !self.ok(vk!(self.t, vkGetPhysicalDeviceSurfaceCapabilitiesKHR(self.pd, self.surface, &mut caps)), "surface capabilities") {
            return false;
        }
        let mut ext = caps.currentExtent;
        if ext.width == 0xFFFF_FFFF {
            ext.width = (caps.minImageExtent.width as i32).max(w.min(caps.maxImageExtent.width as i32)) as u32;
            ext.height = (caps.minImageExtent.height as i32).max(h.min(caps.maxImageExtent.height as i32)) as u32;
        }
        if ext.width == 0 || ext.height == 0 {
            return false;
        }
        let mut count = caps.minImageCount + 1;
        if caps.maxImageCount > 0 && count > caps.maxImageCount {
            count = caps.maxImageCount;
        }
        let mut usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT;
        if caps.supportedUsageFlags & VK_IMAGE_USAGE_TRANSFER_SRC_BIT != 0 {
            usage |= VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
        }
        self.swap_can_dst = caps.supportedUsageFlags & VK_IMAGE_USAGE_TRANSFER_DST_BIT != 0;
        if self.swap_can_dst {
            usage |= VK_IMAGE_USAGE_TRANSFER_DST_BIT;
        }
        let alpha = if caps.supportedCompositeAlpha & VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR != 0 { VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR } else { VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR };
        let si = VkSwapchainCreateInfoKHR {
            sType: VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR,
            surface: self.surface,
            minImageCount: count,
            imageFormat: self.color,
            imageColorSpace: VK_COLOR_SPACE_SRGB_NONLINEAR_KHR,
            imageExtent: ext,
            imageArrayLayers: 1,
            imageUsage: usage,
            imageSharingMode: VK_SHARING_MODE_EXCLUSIVE,
            preTransform: caps.currentTransform,
            compositeAlpha: alpha,
            presentMode: self.present_mode,
            clipped: VK_TRUE,
            oldSwapchain: self.swap,
            ..Default::default()
        };
        let mut fresh = 0;
        if !self.ok(vk!(self.t, vkCreateSwapchainKHR(self.dev, &si, null(), &mut fresh)), "vkCreateSwapchainKHR") {
            return false;
        }
        // the old one and what hung off it, now that the new one exists
        self.drop_swap_views();
        if self.swap != 0 {
            vk!(self.t, vkDestroySwapchainKHR(self.dev, self.swap, null()));
        }
        self.swap = fresh;
        self.swap_w = ext.width as i32;
        self.swap_h = ext.height as i32;
        self.swap_asked = (w, h);
        // dirty until every view, framebuffer and semaphore exists: a failure below must
        // make the next frame start over rather than draw with lists that are short
        self.swap_dirty = true;
        let mut n = 0u32;
        vk!(self.t, vkGetSwapchainImagesKHR(self.dev, self.swap, &mut n, null_mut()));
        let mut imgs = vec![0u64; n as usize];
        vk!(self.t, vkGetSwapchainImagesKHR(self.dev, self.swap, &mut n, imgs.as_mut_ptr()));
        for &img in imgs.iter().take(n as usize) {
            let vi = VkImageViewCreateInfo { sType: VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, image: img, viewType: VK_IMAGE_VIEW_TYPE_2D, format: self.color, subresourceRange: COLOR_RANGE, ..Default::default() };
            let mut view = 0;
            if !self.ok(vk!(self.t, vkCreateImageView(self.dev, &vi, null(), &mut view)), "swapchain view") {
                return false;
            }
            let id: ImageId = self.images.put(Image { img, mem: 0, view, w: self.swap_w, h: self.swap_h, levels: 1, format: self.color, owned: false });
            self.swap_imgs.push(id);
            let Some(fb) = self.create_framebuffer(Pass::Present, id, None) else { return false };
            self.swap_fbs.push(fb);
            let smi = VkSemaphoreCreateInfo { sType: VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO, ..Default::default() };
            let mut s = 0;
            if !self.ok(vk!(self.t, vkCreateSemaphore(self.dev, &smi, null(), &mut s)), "swapchain semaphore") {
                return false;
            }
            self.swap_done.push(s);
        }
        self.swap_dirty = false;
        true
    }

    /// Acquires the image this frame draws into (a second of waiting at most).
    pub fn acquire(&mut self) -> Outcome {
        if self.swap == 0 {
            return Outcome::Failed;
        }
        let r = vk!(self.t, vkAcquireNextImageKHR(self.dev, self.swap, 1_000_000_000, self.slots[self.slot].acquire, 0, &mut self.swap_index));
        match r {
            VK_SUCCESS => Outcome::Done,
            VK_SUBOPTIMAL_KHR => {
                self.swap_dirty = true;
                Outcome::Suboptimal
            }
            VK_ERROR_OUT_OF_DATE_KHR => Outcome::OutOfDate,
            VK_ERROR_DEVICE_LOST => Outcome::Lost,
            _ => Outcome::Failed,
        }
    }

    /// Copies the whole of `retained` (an image an `Xfer` pass left, the swapchain's size)
    /// to the image acquired, which is left as presenting wants it.
    pub fn record_copy_to_swap(&mut self, retained: ImageId) -> bool {
        let (Some(r), Some(d)) = (self.images.get(retained), self.swap_imgs.get(self.swap_index as usize).and_then(|&i| self.images.get(i))) else { return false };
        if !self.rec.open || self.rec.pass.is_some() || !self.swap_can_dst || r.w != d.w || r.h != d.h || r.format != d.format {
            return false;
        }
        let (cmd, src, dst) = (self.cmd(), r.img, d.img);
        self.barrier(cmd, dst, 0, 1, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, XFER, 0, VK_ACCESS_TRANSFER_WRITE_BIT);
        let cp = VkImageCopy { srcSubresource: COLOR_LAYER, dstSubresource: COLOR_LAYER, extent: VkExtent3D { width: r.w as u32, height: r.h as u32, depth: 1 }, ..Default::default() };
        vk!(self.t, vkCmdCopyImage(cmd, src, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, dst, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &cp));
        self.barrier(cmd, dst, 0, 1, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, XFER, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, VK_ACCESS_TRANSFER_WRITE_BIT, 0);
        true
    }

    /// The acquired image, left ready to present by a pass, made an attachment again so a
    /// `PresentLoad` pass can draw over what it holds.
    pub fn record_reopen_swap(&mut self) -> bool {
        let Some(t) = self.swap_imgs.get(self.swap_index as usize).and_then(|&i| self.images.get(i)) else { return false };
        if !self.rec.open || self.rec.pass.is_some() {
            return false;
        }
        self.barrier(self.cmd(), t.img, 0, 1, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, OUTPUT, OUTPUT, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_COLOR_ATTACHMENT_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT);
        true
    }

    /// Copies a rectangle of the acquired image, drawn and ready to present, into a
    /// read-back buffer, and leaves it ready to present again.
    pub fn record_read_swap(&mut self, out: BufId, x: i32, y: i32, w: i32, h: i32) -> bool {
        let (Some(t), Some(b)) = (self.swap_imgs.get(self.swap_index as usize).and_then(|&i| self.images.get(i)), self.bufs.get(out)) else { return false };
        let inside = x >= 0 && y >= 0 && w > 0 && h > 0 && x.checked_add(w).is_some_and(|e| e <= t.w) && y.checked_add(h).is_some_and(|e| e <= t.h);
        if !self.rec.open || self.rec.pass.is_some() || !inside || w as u64 * h as u64 * 4 > b.size {
            return false;
        }
        let (cmd, img, buf) = (self.cmd(), t.img, b.b);
        self.barrier(cmd, img, 0, 1, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, OUTPUT, XFER, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_TRANSFER_READ_BIT);
        let r = VkBufferImageCopy { imageSubresource: COLOR_LAYER, imageOffset: VkOffset3D { x, y, z: 0 }, imageExtent: VkExtent3D { width: w as u32, height: h as u32, depth: 1 }, ..Default::default() };
        vk!(self.t, vkCmdCopyImageToBuffer(cmd, img, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, buf, 1, &r));
        self.barrier(cmd, img, 0, 1, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, XFER, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, VK_ACCESS_TRANSFER_READ_BIT, 0);
        true
    }

    /// Presents the acquired image; `changed` is the one rectangle of it that did, for a
    /// compositor that redraws only that (VK_KHR_incremental_present, where there is one).
    pub fn present(&mut self, changed: Option<(i32, i32, u32, u32)>) -> Outcome {
        if self.swap == 0 || self.swap_index as usize >= self.swap_done.len() {
            return Outcome::Failed;
        }
        let rect = changed.map(|(x, y, w, h)| VkRectLayerKHR { offset: VkOffset2D { x, y }, extent: VkExtent2D { width: w, height: h }, layer: 0 });
        let region = VkPresentRegionKHR { rectangleCount: 1, pRectangles: rect.as_ref().map_or(null(), |r| r) };
        let regions = VkPresentRegionsKHR { sType: VK_STRUCTURE_TYPE_PRESENT_REGIONS_KHR, swapchainCount: 1, pRegions: &region, ..Default::default() };
        let pi = VkPresentInfoKHR {
            sType: VK_STRUCTURE_TYPE_PRESENT_INFO_KHR,
            pNext: if self.incremental && rect.is_some() { (&regions as *const VkPresentRegionsKHR).cast() } else { null() },
            waitSemaphoreCount: 1,
            pWaitSemaphores: &self.swap_done[self.swap_index as usize],
            swapchainCount: 1,
            pSwapchains: &self.swap,
            pImageIndices: &self.swap_index,
            ..Default::default()
        };
        match vk!(self.t, vkQueuePresentKHR(self.q, &pi)) {
            VK_SUCCESS => Outcome::Done,
            VK_SUBOPTIMAL_KHR => {
                self.swap_dirty = true;
                Outcome::Suboptimal
            }
            VK_ERROR_OUT_OF_DATE_KHR => {
                self.swap_dirty = true;
                Outcome::OutOfDate
            }
            VK_ERROR_DEVICE_LOST => Outcome::Lost,
            _ => Outcome::Failed,
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // whatever is running finishes first (on a lost device the call fails, which is fine)
        vk!(self.t, vkDeviceWaitIdle(self.dev));
        for i in 0..2 {
            for r in core::mem::take(&mut self.slots[i].retired) {
                self.destroy(r);
            }
        }
        self.drop_swap_views();
        for b in self.bufs.drain() {
            self.destroy(Retired::Buf(b));
        }
        for f in self.fbs.drain() {
            self.destroy(Retired::Fb(f.fb));
        }
        for i in self.images.drain() {
            self.destroy(Retired::Image(i));
        }
        for p in self.pipes.drain() {
            self.destroy(Retired::Pipe(p.p));
        }
        for m in self.modules.drain() {
            self.destroy(Retired::Module(m));
        }
        if self.swap != 0 {
            vk!(self.t, vkDestroySwapchainKHR(self.dev, self.swap, null()));
        }
        for s in &self.slots {
            if s.fence != 0 {
                vk!(self.t, vkDestroyFence(self.dev, s.fence, null()));
            }
            if s.acquire != 0 {
                vk!(self.t, vkDestroySemaphore(self.dev, s.acquire, null()));
            }
        }
        if self.cpool != 0 {
            vk!(self.t, vkDestroyCommandPool(self.dev, self.cpool, null()));
        }
        for &p in &self.pools {
            vk!(self.t, vkDestroyDescriptorPool(self.dev, p, null()));
        }
        if self.pl != 0 {
            vk!(self.t, vkDestroyPipelineLayout(self.dev, self.pl, null()));
        }
        if self.dsl != 0 {
            vk!(self.t, vkDestroyDescriptorSetLayout(self.dev, self.dsl, null()));
        }
        for &s in &self.samplers {
            if s != 0 {
                vk!(self.t, vkDestroySampler(self.dev, s, null()));
            }
        }
        for &rp in &self.rp {
            if rp != 0 {
                vk!(self.t, vkDestroyRenderPass(self.dev, rp, null()));
            }
        }
        vk!(self.t, vkDestroyDevice(self.dev, null()));
        if self.surface != 0 {
            vk!(self.t, vkDestroySurfaceKHR(self.inst, self.surface, null()));
        }
        vk!(self.t, vkDestroyInstance(self.inst, null()));
    }
}
