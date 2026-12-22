//! Video decoded on the GPU (DIL's dil_video_d3d11.cpp): a device of the decoders' own on
//! the renderer's adapter, the driver's video processor, and the textures the two devices
//! share. FFmpeg decodes on the first; [`Converter`] turns each decoded surface into an RGBA
//! texture (colours, rotation, HDR's tone mapping, all the driver's), on the decoding
//! thread; the renderer's thread opens that texture on its own device and copies it
//! ([`Opened`]). No picture passes through the CPU.
//!
//! Why not the renderer's own device: the decoders' work then went through the device the
//! frames are drawn with, and a frame waited for it -- 95-160 ms around each video shown
//! (an app, 2026-11-21).
//!
//! The slots, sizes and ids are checked as d3d11.rs's are (tools/com-layout).

use super::*;

const IID_ID3D11VideoDevice: Guid = Guid(0x10EC_4D5B, 0x975A, 0x4689, [0xB9, 0xE4, 0xD0, 0xAA, 0xC3, 0x0F, 0xE3, 0x33]);
const IID_ID3D11VideoContext: Guid = Guid(0x61F2_1C45, 0x3C0E, 0x4A74, [0x9C, 0xEA, 0x67, 0x10, 0x0D, 0x9A, 0xD5, 0xE4]);
const IID_ID3D11VideoContext1: Guid = Guid(0xA7F0_26DA, 0xA5F8, 0x4487, [0xA5, 0x64, 0x15, 0xE3, 0x43, 0x57, 0x65, 0x1E]);
const IID_ID3D11Device1: Guid = Guid(0xA04B_FB29, 0x08EF, 0x43D6, [0xA4, 0x9C, 0xA9, 0xBD, 0xBD, 0xCB, 0xE6, 0x86]);
const IID_IDXGIResource1: Guid = Guid(0x3096_1379, 0x4609, 0x4A41, [0x99, 0x8E, 0x54, 0xFE, 0x56, 0x7E, 0xE0, 0xC1]);
const IID_IDXGIKeyedMutex: Guid = Guid(0x9D8E_1289, 0xD7B3, 0x465F, [0x81, 0x26, 0x25, 0x0E, 0x34, 0x9A, 0xF8, 0x5D]);
const IID_ID3D10Multithread: Guid = Guid(0x9B7E_4E00, 0x342C, 0x4106, [0xA1, 0x9F, 0x4F, 0x27, 0x04, 0xF6, 0x89, 0xF0]);

pub const D3D_DRIVER_TYPE_UNKNOWN: u32 = 0;
pub const D3D11_CREATE_DEVICE_VIDEO_SUPPORT: u32 = 0x800;
pub const D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX: u32 = 0x100;
pub const D3D11_RESOURCE_MISC_SHARED_NTHANDLE: u32 = 0x800;
pub const DXGI_SHARED_RESOURCE_READ: u32 = 0x8000_0000;
pub const DXGI_SHARED_RESOURCE_WRITE: u32 = 1;
pub const D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE: u32 = 0;
pub const D3D11_VIDEO_USAGE_PLAYBACK_NORMAL: u32 = 0;
pub const D3D11_VPIV_DIMENSION_TEXTURE2D: u32 = 1;
pub const D3D11_VPOV_DIMENSION_TEXTURE2D: u32 = 1;
pub const D3D11_VIDEO_PROCESSOR_ROTATION_IDENTITY: u32 = 0;
pub const D3D11_VIDEO_PROCESSOR_ROTATION_90: u32 = 1;
pub const D3D11_VIDEO_PROCESSOR_ROTATION_180: u32 = 2;
pub const D3D11_VIDEO_PROCESSOR_ROTATION_270: u32 = 3;
pub const DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709: u32 = 0;
pub const DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601: u32 = 6;
pub const DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601: u32 = 7;
pub const DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709: u32 = 8;
pub const DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709: u32 = 9;
pub const DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P2020: u32 = 10;
pub const DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P2020: u32 = 11;
pub const DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020: u32 = 13;
pub const DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020: u32 = 18;

const SLOT_ID3D11DeviceContext1_Flush: usize = 111;
const SLOT_ID3D11Device1_OpenSharedResource1: usize = 48;
const SLOT_IDXGIResource1_CreateSharedHandle: usize = 13;
const SLOT_IDXGIKeyedMutex_AcquireSync: usize = 8;
const SLOT_IDXGIKeyedMutex_ReleaseSync: usize = 9;
const SLOT_ID3D10Multithread_SetMultithreadProtected: usize = 5;
const SLOT_ID3D11VideoDevice_CreateVideoProcessor: usize = 4;
const SLOT_ID3D11VideoDevice_CreateVideoProcessorInputView: usize = 8;
const SLOT_ID3D11VideoDevice_CreateVideoProcessorOutputView: usize = 9;
const SLOT_ID3D11VideoDevice_CreateVideoProcessorEnumerator: usize = 10;
const SLOT_ID3D11VideoContext_VideoProcessorSetOutputTargetRect: usize = 13;
const SLOT_ID3D11VideoContext_VideoProcessorSetStreamFrameFormat: usize = 27;
const SLOT_ID3D11VideoContext_VideoProcessorSetStreamSourceRect: usize = 30;
const SLOT_ID3D11VideoContext_VideoProcessorSetStreamDestRect: usize = 31;
const SLOT_ID3D11VideoContext_VideoProcessorSetStreamAutoProcessingMode: usize = 37;
const SLOT_ID3D11VideoContext_VideoProcessorBlt: usize = 53;
const SLOT_ID3D11VideoContext_VideoProcessorSetStreamRotation: usize = 63;
const SLOT_ID3D11VideoContext1_VideoProcessorSetOutputColorSpace1: usize = 70;
const SLOT_ID3D11VideoContext1_VideoProcessorSetStreamColorSpace1: usize = 74;

const SIZE_D3D11_VIDEO_PROCESSOR_CONTENT_DESC: usize = 40;
const SIZE_D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC: usize = 16;
const SIZE_D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC: usize = 16;
const SIZE_D3D11_VIDEO_PROCESSOR_STREAM: usize = 72;

#[repr(C)]
#[derive(Default)]
struct ContentDesc {
    input_frame_format: u32,
    input_frame_rate: [u32; 2],
    input_width: u32,
    input_height: u32,
    output_frame_rate: [u32; 2],
    output_width: u32,
    output_height: u32,
    usage: u32,
}

#[repr(C)]
struct InputViewDesc {
    fourcc: u32,
    view_dimension: u32,
    mip_slice: u32,
    array_slice: u32,
}

#[repr(C)]
struct OutputViewDesc {
    view_dimension: u32,
    /// Texture2D.MipSlice; the rest is its array form's
    mip_slice: u32,
    array: [u32; 2],
}

#[repr(C)]
struct Stream {
    enable: i32,
    output_index: u32,
    input_frame_or_field: u32,
    past_frames: u32,
    future_frames: u32,
    past_surfaces: *const Obj,
    input_surface: Obj,
    future_surfaces: *const Obj,
    past_surfaces_right: *const Obj,
    input_surface_right: Obj,
    future_surfaces_right: *const Obj,
}

const _: () = {
    assert!(size_of::<ContentDesc>() == SIZE_D3D11_VIDEO_PROCESSOR_CONTENT_DESC);
    assert!(size_of::<InputViewDesc>() == SIZE_D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC);
    assert!(size_of::<OutputViewDesc>() == SIZE_D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC);
    assert!(size_of::<Stream>() == SIZE_D3D11_VIDEO_PROCESSOR_STREAM);
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(h: *mut c_void) -> i32;
}

const S_OK: Hresult = 0;

/// A device for threads other than its own: only what Direct3D lets any thread call is
/// reached through it (making resources, asking for its adapter), never its context.
pub struct AnyThreadDevice(Com);

// SAFETY: (UNSAFE_LEDGER #27) ID3D11Device is free-threaded, and so is its reference count.
unsafe impl Send for AnyThreadDevice {}
// SAFETY: as above.
unsafe impl Sync for AnyThreadDevice {}

impl Device {
    pub fn for_any_thread(&self) -> AnyThreadDevice {
        AnyThreadDevice(self.0.clone())
    }
}

impl AnyThreadDevice {
    /// Whether both are the same device.
    pub fn same(&self, other: &AnyThreadDevice) -> bool {
        self.0.0 == other.0.0
    }

    /// A device for decoders on this one's adapter, so that each can open what the other
    /// shares. Every decoding thread uses it, and FFmpeg calls it from each: its context is
    /// made to take turns.
    pub fn decoder_device(&self) -> Result<AnyThreadDevice, Hresult> {
        let adapter = Device(self.0.clone()).adapter()?;
        let flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let create = |levels: &[u32]| {
            let mut dev = null_mut();
            // SAFETY: a live adapter (the driver type is then "unknown"), one out pointer,
            // the levels as long as said.
            let hr = unsafe { D3D11CreateDevice(adapter.0, D3D_DRIVER_TYPE_UNKNOWN, null_mut(), flags, levels.as_ptr(), levels.len() as u32, D3D11_SDK_VERSION, &mut dev, null_mut(), null_mut()) };
            Com::made(hr, dev)
        };
        // (a runtime that does not know 11.1 refuses the list)
        let dev = match create(&levels) {
            Err(E_INVALIDARG) => create(&levels[1..])?,
            made => made?,
        };
        if let Ok(mt) = dev.query(&IID_ID3D10Multithread) {
            // SAFETY: ID3D10Multithread::SetMultithreadProtected(BOOL).
            unsafe { slot::<unsafe extern "system" fn(Obj, i32) -> i32>(mt.0, SLOT_ID3D10Multithread_SetMultithreadProtected)(mt.0, 1) };
        }
        Ok(AnyThreadDevice(dev))
    }

    /// The raw ID3D11Device, with the reference this held: for FFmpeg, which lets go of it.
    pub fn into_raw(self) -> *mut c_void {
        let p = self.0.0;
        core::mem::forget(self.0);
        p
    }
}

/// A texture both devices reach: made on the decoders', opened on the renderer's by its
/// handle. Its keyed mutex says whose turn it is: key 0, the decoder may write it; key 1,
/// written, the renderer may read it. One never shown (skipped, dropped by a seek) comes back
/// still at key 1, so the decoder takes either.
pub struct SharedTexture {
    tex: Com,
    mutex: Com,
    handle: *mut c_void,
    /// the video processor's view of it, and the enumerator that was made with
    view: Option<(Com, Obj)>,
    w: u32,
    h: u32,
    serial: u64,
}

// SAFETY: (UNSAFE_LEDGER #27) the texture, its view and its mutex belong to the decoders'
// device, whose objects are free-threaded; one thread has the SharedTexture at a time, and
// the renderer's reads only its handle, size and serial.
unsafe impl Send for SharedTexture {}
// SAFETY: as above: what is reached through `&` is only read.
unsafe impl Sync for SharedTexture {}

impl Drop for SharedTexture {
    fn drop(&mut self) {
        // SAFETY: the NT handle CreateSharedHandle gave, closed once.
        unsafe { CloseHandle(self.handle) };
    }
}

/// Whether the mutex was had at `key` without waiting.
fn acquire(mutex: &Com, key: u64) -> bool {
    // SAFETY: IDXGIKeyedMutex::AcquireSync(key, milliseconds). WAIT_TIMEOUT is a success
    // code that is not S_OK.
    unsafe { slot::<unsafe extern "system" fn(Obj, u64, u32) -> Hresult>(mutex.0, SLOT_IDXGIKeyedMutex_AcquireSync)(mutex.0, key, 0) == S_OK }
}

fn release(mutex: &Com, key: u64) {
    // SAFETY: IDXGIKeyedMutex::ReleaseSync(key), by the side that holds it.
    unsafe { slot::<unsafe extern "system" fn(Obj, u64) -> Hresult>(mutex.0, SLOT_IDXGIKeyedMutex_ReleaseSync)(mutex.0, key) };
}

impl SharedTexture {
    fn new(dev: &Com, w: u32, h: u32) -> Result<SharedTexture, Hresult> {
        static SERIAL: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);
        let mut d = Texture2dDesc::new(w, h, DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE);
        d.misc_flags = D3D11_RESOURCE_MISC_SHARED_NTHANDLE | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX;
        let tex = Device(dev.clone()).create_texture2d(&d, None)?.0;
        let mutex = tex.query(&IID_IDXGIKeyedMutex)?;
        let res = tex.query(&IID_IDXGIResource1)?;
        let mut handle = null_mut();
        // SAFETY: IDXGIResource1::CreateSharedHandle: no attributes, read and write, no name.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const c_void, u32, *const u16, *mut *mut c_void) -> Hresult>(res.0, SLOT_IDXGIResource1_CreateSharedHandle)(res.0, null(), DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE, null(), &mut handle) };
        if hr < 0 || handle.is_null() {
            return Err(if hr < 0 { hr } else { E_FAIL });
        }
        Ok(SharedTexture { tex, mutex, handle, view: None, w, h, serial: SERIAL.fetch_add(1, core::sync::atomic::Ordering::Relaxed) })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    /// Which one it is, for as long as the program runs: what the renderer's side keeps its
    /// [`Opened`] by.
    pub fn serial(&self) -> u64 {
        self.serial
    }
}

/// A decoded surface, as FFmpeg has it.
pub struct Surface {
    /// the ID3D11Texture2D the decoder writes, an array, and the picture's slice of it
    pub texture: *mut c_void,
    pub slice: u32,
    /// the picture in it: the surface is aligned up
    pub picture: Rect,
    /// a DXGI_COLOR_SPACE_YCBCR_*
    pub colours: u32,
    /// degrees clockwise: 0, 90, 180 or 270
    pub rotation: i32,
}

struct Processor {
    enumerator: Com,
    processor: Com,
    input: (u32, u32),
    output: (u32, u32),
}

/// The decoding thread's side: decoded surfaces into shared RGBA textures.
pub struct Converter {
    device: Com,
    context: Com,
    video_device: Com,
    video_context: Com,
    /// Windows 10's, which takes the colour spaces
    video_context1: Option<Com>,
    made: Option<Processor>,
    /// the texture the views below are of
    input_texture: Obj,
    /// by array slice
    inputs: Vec<(u32, Com)>,
}

// SAFETY: (UNSAFE_LEDGER #27) made and used by one decoding thread at a time; the context
// under it is called only inside convert(), under FFmpeg's lock on it.
unsafe impl Send for Converter {}

impl Converter {
    /// # Safety
    /// `device` and `context` are the live ID3D11Device and its immediate
    /// ID3D11DeviceContext that FFmpeg decodes with.
    pub unsafe fn new(device: *mut c_void, context: *mut c_void) -> Result<Converter, Hresult> {
        if device.is_null() || context.is_null() {
            return Err(E_INVALIDARG);
        }
        // SAFETY: the caller's word: live COM objects. A count is taken for each (the clone)
        // and the caller's own is not given back (the forget).
        let of = |p: Obj| {
            let theirs = Com(p);
            let ours = theirs.clone();
            core::mem::forget(theirs);
            ours
        };
        let (device, context) = (of(device), of(context));
        let video_device = device.query(&IID_ID3D11VideoDevice)?;
        let video_context = context.query(&IID_ID3D11VideoContext)?;
        let video_context1 = video_context.query(&IID_ID3D11VideoContext1).ok();
        Ok(Converter { device, context, video_device, video_context, video_context1, made: None, input_texture: null_mut(), inputs: Vec::new() })
    }

    fn processor(&self, input: (u32, u32), output: (u32, u32)) -> Result<Processor, Hresult> {
        let d = ContentDesc { input_frame_format: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, input_width: input.0, input_height: input.1, output_width: output.0, output_height: output.1, usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, ..ContentDesc::default() };
        let dev = &self.video_device;
        let mut out = null_mut();
        // SAFETY: ID3D11VideoDevice::CreateVideoProcessorEnumerator(desc, out).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const ContentDesc, *mut Obj) -> Hresult>(dev.0, SLOT_ID3D11VideoDevice_CreateVideoProcessorEnumerator)(dev.0, &d, &mut out) };
        let enumerator = Com::made(hr, out)?;
        let mut out = null_mut();
        // SAFETY: ID3D11VideoDevice::CreateVideoProcessor(enumerator, rate conversion 0, out).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u32, *mut Obj) -> Hresult>(dev.0, SLOT_ID3D11VideoDevice_CreateVideoProcessor)(dev.0, enumerator.0, 0, &mut out) };
        Ok(Processor { processor: Com::made(hr, out)?, enumerator, input, output })
    }

    /// `s` converted to `w` x `h`, into one of `free` (those of the size are used, others let
    /// go) or a new texture, left at key 1 for the renderer.
    ///
    /// # Safety
    /// `s.texture` is a live ID3D11Texture2D of this converter's device, and the decoder
    /// does not write the slice meanwhile (the frame that names it is held). The caller
    /// holds FFmpeg's lock on the context.
    pub unsafe fn convert(&mut self, s: &Surface, w: u32, h: u32, mut free: impl FnMut() -> Option<SharedTexture>) -> Result<SharedTexture, Hresult> {
        if s.texture.is_null() || w == 0 || h == 0 {
            return Err(E_INVALIDARG);
        }
        let input = {
            let mut d = Texture2dDesc::default();
            // SAFETY: ID3D11Texture2D::GetDesc on the caller's live texture.
            unsafe { slot::<unsafe extern "system" fn(Obj, *mut Texture2dDesc)>(s.texture, SLOT_ID3D11Texture2D_GetDesc)(s.texture, &mut d) };
            (d.width, d.height)
        };
        if !self.made.as_ref().is_some_and(|p| p.input == input && p.output == (w, h)) {
            self.inputs.clear();
            self.made = Some(self.processor(input, (w, h))?);
            let (vc, p) = (&self.video_context, &self.made.as_ref().expect("just made").processor);
            // SAFETY: ID3D11VideoContext::VideoProcessorSetStreamAutoProcessingMode(processor,
            // stream 0, FALSE): the driver's own "enhancements" off.
            unsafe { slot::<unsafe extern "system" fn(Obj, Obj, u32, i32)>(vc.0, SLOT_ID3D11VideoContext_VideoProcessorSetStreamAutoProcessingMode)(vc.0, p.0, 0, 0) };
        }
        if self.input_texture != s.texture {
            self.inputs.clear();
            self.input_texture = s.texture;
        }
        let made = self.made.as_ref().expect("made above");
        let view = match self.inputs.iter().position(|v| v.0 == s.slice) {
            Some(i) => i,
            None => {
                let d = InputViewDesc { fourcc: 0, view_dimension: D3D11_VPIV_DIMENSION_TEXTURE2D, mip_slice: 0, array_slice: s.slice };
                let dev = &self.video_device;
                let mut out = null_mut();
                // SAFETY: ID3D11VideoDevice::CreateVideoProcessorInputView(resource,
                // enumerator, desc, out); a slice the texture has not is refused.
                let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, Obj, *const InputViewDesc, *mut Obj) -> Hresult>(dev.0, SLOT_ID3D11VideoDevice_CreateVideoProcessorInputView)(dev.0, s.texture, made.enumerator.0, &d, &mut out) };
                self.inputs.push((s.slice, Com::made(hr, out)?));
                self.inputs.len() - 1
            }
        };

        // a texture of the size at key 0, held here: one shown (key 0) or never shown (key
        // 1) -- the frame that held it is gone either way -- or a new one
        let mut out = loop {
            match free() {
                Some(t) if t.size() == (w, h) && (acquire(&t.mutex, 0) || acquire(&t.mutex, 1)) => break t,
                Some(_) => {} // a size gone by, or still the renderer's: let it go
                None => {
                    let t = SharedTexture::new(&self.device, w, h)?;
                    if !acquire(&t.mutex, 0) {
                        return Err(E_FAIL);
                    }
                    break t;
                }
            }
        };
        let r = self.blit(view, s, &mut out);
        release(&out.mutex, u64::from(r.is_ok()));
        r.map(|()| out)
    }

    fn blit(&self, view: usize, s: &Surface, out: &mut SharedTexture) -> Result<(), Hresult> {
        let made = self.made.as_ref().expect("convert made it");
        if out.view.as_ref().is_none_or(|v| v.1 != made.enumerator.0) {
            let d = OutputViewDesc { view_dimension: D3D11_VPOV_DIMENSION_TEXTURE2D, mip_slice: 0, array: [0; 2] };
            let dev = &self.video_device;
            let mut v = null_mut();
            // SAFETY: ID3D11VideoDevice::CreateVideoProcessorOutputView(resource, enumerator,
            // desc, out).
            let hr = unsafe { slot::<unsafe extern "system" fn(Obj, Obj, Obj, *const OutputViewDesc, *mut Obj) -> Hresult>(dev.0, SLOT_ID3D11VideoDevice_CreateVideoProcessorOutputView)(dev.0, out.tex.0, made.enumerator.0, &d, &mut v) };
            out.view = Some((Com::made(hr, v)?, made.enumerator.0));
        }
        let target = out.view.as_ref().expect("made above").0.0;
        let dst = Rect { left: 0, top: 0, right: out.w as i32, bottom: out.h as i32 };
        let turn = match s.rotation {
            90 => D3D11_VIDEO_PROCESSOR_ROTATION_90,
            180 => D3D11_VIDEO_PROCESSOR_ROTATION_180,
            270 => D3D11_VIDEO_PROCESSOR_ROTATION_270,
            _ => D3D11_VIDEO_PROCESSOR_ROTATION_IDENTITY,
        };
        let stream = Stream {
            enable: 1,
            output_index: 0,
            input_frame_or_field: 0,
            past_frames: 0,
            future_frames: 0,
            past_surfaces: null(),
            input_surface: self.inputs[view].1.0,
            future_surfaces: null(),
            past_surfaces_right: null(),
            input_surface_right: null_mut(),
            future_surfaces_right: null(),
        };
        type SetRect = unsafe extern "system" fn(Obj, Obj, u32, i32, *const Rect);
        let (vc, p) = (self.video_context.0, made.processor.0);
        // SAFETY: ID3D11VideoContext's VideoProcessor* calls on a processor, and views, of
        // this device; each rectangle and the stream are read during the call.
        let hr = unsafe {
            slot::<SetRect>(vc, SLOT_ID3D11VideoContext_VideoProcessorSetStreamSourceRect)(vc, p, 0, 1, &s.picture);
            slot::<SetRect>(vc, SLOT_ID3D11VideoContext_VideoProcessorSetStreamDestRect)(vc, p, 0, 1, &dst);
            slot::<unsafe extern "system" fn(Obj, Obj, i32, *const Rect)>(vc, SLOT_ID3D11VideoContext_VideoProcessorSetOutputTargetRect)(vc, p, 1, &dst);
            slot::<unsafe extern "system" fn(Obj, Obj, u32, i32, u32)>(vc, SLOT_ID3D11VideoContext_VideoProcessorSetStreamRotation)(vc, p, 0, i32::from(turn != D3D11_VIDEO_PROCESSOR_ROTATION_IDENTITY), turn);
            slot::<unsafe extern "system" fn(Obj, Obj, u32, u32)>(vc, SLOT_ID3D11VideoContext_VideoProcessorSetStreamFrameFormat)(vc, p, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            if let Some(vc1) = &self.video_context1 {
                slot::<unsafe extern "system" fn(Obj, Obj, u32, u32)>(vc1.0, SLOT_ID3D11VideoContext1_VideoProcessorSetStreamColorSpace1)(vc1.0, p, 0, s.colours);
                slot::<unsafe extern "system" fn(Obj, Obj, u32)>(vc1.0, SLOT_ID3D11VideoContext1_VideoProcessorSetOutputColorSpace1)(vc1.0, p, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            }
            let hr = slot::<unsafe extern "system" fn(Obj, Obj, Obj, u32, u32, *const Stream) -> Hresult>(vc, SLOT_ID3D11VideoContext_VideoProcessorBlt)(vc, p, target, 0, 1, &stream);
            // to the GPU now, not with the decoder's next batch
            slot::<unsafe extern "system" fn(Obj)>(self.context.0, SLOT_ID3D11DeviceContext1_Flush)(self.context.0);
            hr
        };
        if hr < 0 { Err(hr) } else { Ok(()) }
    }
}

/// The renderer's side of a [`SharedTexture`], on the renderer's device and thread.
pub struct Opened {
    tex: Texture2d,
    mutex: Com,
}

impl Opened {
    pub fn new(dev: &Device, t: &SharedTexture) -> Result<Opened, Hresult> {
        let dev1 = dev.0.query(&IID_ID3D11Device1)?;
        let mut out = null_mut();
        // SAFETY: ID3D11Device1::OpenSharedResource1(handle, iid, out) with the live handle
        // `t` holds.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void, *const Guid, *mut Obj) -> Hresult>(dev1.0, SLOT_ID3D11Device1_OpenSharedResource1)(dev1.0, t.handle, &IID_ID3D11Texture2D, &mut out) };
        let tex = Com::made(hr, out)?;
        Ok(Opened { mutex: tex.query(&IID_IDXGIKeyedMutex)?, tex: Texture2d(tex) })
    }

    /// Its picture into `dst`, of its size and format. True, with nothing copied, when the
    /// decoder has not let go of it: the picture shown stays.
    pub fn copy_to(&self, ctx: &Context, dst: &Texture2d) -> bool {
        // Key 1: written and not read yet. Key 0: read before (the same frame put up again,
        // after a lost device or a resize); the decoder does not write it while the frame
        // holds it.
        if !acquire(&self.mutex, 1) && !acquire(&self.mutex, 0) {
            return true;
        }
        let ok = ctx.copy_resource(dst, &self.tex);
        release(&self.mutex, 0);
        ok
    }
}
