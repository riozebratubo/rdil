//! Windows Imaging Component, for the pictures rdil hands to the system's own decoders
//! (DIL's dil_heic_win32.cpp: HEIC, through the HEIF Image Extensions and the HEVC Video
//! Extensions). One call: a file's bytes in, 32-bit RGBA and the Exif orientation out.
//!
//! Hand-written COM, the slots taken from the compiler's layout of wincodec.h
//! (`cl /d1reportSingleClassLayout`). COM is joined multithreaded on whichever thread
//! decodes and left again when done; a thread already in COM some other way is used as it
//! is.

use core::ffi::c_void;
use core::ptr::{null, null_mut};

type Hresult = i32;
type Obj = *mut c_void;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const CLSID_WIC_IMAGING_FACTORY: Guid = Guid(0x317D_06E8, 0x5F24, 0x433D, [0xBD, 0xF7, 0x79, 0xCE, 0x68, 0xD8, 0xAB, 0xC2]);
const IID_IWIC_IMAGING_FACTORY: Guid = Guid(0xEC5E_C8A9, 0xC395, 0x4314, [0x9C, 0x77, 0x54, 0xD7, 0xA9, 0x35, 0xFF, 0x70]);
const GUID_WIC_PIXEL_FORMAT_32BPP_RGBA: Guid = Guid(0xF5C7_AD2D, 0x6A8D, 0x43DD, [0xA7, 0xA8, 0xA2, 0x99, 0x35, 0x26, 0x1A, 0xE9]);
const WINCODEC_ERR_COMPONENTNOTFOUND: u32 = 0x8898_2F50;
const COINIT_MULTITHREADED: u32 = 0;
const CLSCTX_INPROC_SERVER: u32 = 1;
const WIC_DECODE_METADATA_CACHE_ON_DEMAND: i32 = 0;
const VT_UI2: u16 = 18;

// vtable slots
const RELEASE: usize = 2;
const FACTORY_CREATE_DECODER_FROM_STREAM: usize = 4;
const FACTORY_CREATE_STREAM: usize = 14;
const FACTORY_CREATE_BITMAP_SCALER: usize = 11;
const SCALER_INITIALIZE: usize = 8;
const WIC_INTERPOLATION_FANT: i32 = 3;
const STREAM_INITIALIZE_FROM_MEMORY: usize = 16;
const DECODER_GET_FRAME: usize = 13;
const SOURCE_GET_SIZE: usize = 3;
const SOURCE_COPY_PIXELS: usize = 7;
const FRAME_GET_METADATA_QUERY_READER: usize = 8;
const QUERY_GET_METADATA_BY_NAME: usize = 5;

/// PROPVARIANT: 24 bytes, its type first and a 16-bit value at 8.
#[repr(C)]
pub(crate) struct PropVariant {
    vt: u16,
    reserved: [u16; 3],
    ui_val: u16,
    rest: [u8; 14],
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> Hresult;
    fn CoUninitialize();
    fn CoCreateInstance(clsid: *const Guid, outer: Obj, clsctx: u32, iid: *const Guid, out: *mut Obj) -> Hresult;
    pub(crate) fn PropVariantClear(v: *mut PropVariant) -> Hresult;
}

#[link(name = "windowscodecs")]
unsafe extern "system" {
    fn WICConvertBitmapSource(format: *const Guid, src: Obj, out: *mut Obj) -> Hresult;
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

/// A COM reference, released when it goes.
struct Com(Obj);

impl Drop for Com {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: IUnknown::Release, on a reference this holds.
            unsafe { slot::<unsafe extern "system" fn(Obj) -> u32>(self.0, RELEASE)(self.0) };
        }
    }
}

/// COM joined on this thread for the length of a decode.
struct ComThread(Hresult);

impl Drop for ComThread {
    fn drop(&mut self) {
        if self.0 >= 0 {
            // SAFETY: balances the CoInitializeEx that succeeded.
            unsafe { CoUninitialize() };
        }
    }
}

/// Why WIC gave no pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WicError {
    /// Windows Imaging Component is not there
    NoWic,
    /// it would not read the bytes from memory
    NoStream,
    /// no codec for the container (a component the system does not have)
    NoCodec,
    /// it could not read the file
    NoDecoder,
    /// no picture in the file it can find
    NoFrame,
    /// the pixels would not come as RGBA, or would not come at all: the codec for
    /// what is inside the container is what is missing
    NoPixels,
    /// no size, or more than `max_pixels`
    BadSize,
}

/// A decoded picture: straight RGBA, top row first, and the Exif orientation WIC reports
/// (1 when it applied it itself or the file has none).
pub struct WicPicture {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub orientation: i32,
}

/// The first frame of a picture file's bytes, by whichever codec WIC finds for it.
pub fn decode_rgba(data: &[u8], max_pixels: u64) -> Result<WicPicture, WicError> {
    decode(data, max_pixels, 0)
}

/// The same, fitted into a `side` x `side` square by WIC's own scaler (Fant), never made
/// larger than it is (an app's phone thumbnails, D95).
pub fn decode_rgba_fit(data: &[u8], side: u32) -> Result<WicPicture, WicError> {
    decode(data, u64::MAX, side.max(1))
}

fn decode(data: &[u8], max_pixels: u64, fit: u32) -> Result<WicPicture, WicError> {
    // SAFETY: plain COM: each object is made by the call before it and used by its own
    // vtable (the slots above), every reference released by `Com`; `data` outlives the
    // stream over it, which is dropped before this returns; buffers are as long as said.
    unsafe {
        let _com = ComThread(CoInitializeEx(null_mut(), COINIT_MULTITHREADED));
        let mut factory = Com(null_mut());
        if CoCreateInstance(&CLSID_WIC_IMAGING_FACTORY, null_mut(), CLSCTX_INPROC_SERVER, &IID_IWIC_IMAGING_FACTORY, &mut factory.0) < 0 || factory.0.is_null() {
            return Err(WicError::NoWic);
        }
        let mut stream = Com(null_mut());
        let create_stream: unsafe extern "system" fn(Obj, *mut Obj) -> Hresult = slot(factory.0, FACTORY_CREATE_STREAM);
        if create_stream(factory.0, &mut stream.0) < 0 || stream.0.is_null() {
            return Err(WicError::NoStream);
        }
        let init: unsafe extern "system" fn(Obj, *mut u8, u32) -> Hresult = slot(stream.0, STREAM_INITIALIZE_FROM_MEMORY);
        if init(stream.0, data.as_ptr() as *mut u8, data.len() as u32) < 0 {
            return Err(WicError::NoStream);
        }
        let mut decoder = Com(null_mut());
        let from_stream: unsafe extern "system" fn(Obj, Obj, *const Guid, i32, *mut Obj) -> Hresult = slot(factory.0, FACTORY_CREATE_DECODER_FROM_STREAM);
        let hr = from_stream(factory.0, stream.0, null(), WIC_DECODE_METADATA_CACHE_ON_DEMAND, &mut decoder.0);
        if hr < 0 || decoder.0.is_null() {
            return Err(if hr as u32 == WINCODEC_ERR_COMPONENTNOTFOUND { WicError::NoCodec } else { WicError::NoDecoder });
        }
        let mut frame = Com(null_mut());
        let get_frame: unsafe extern "system" fn(Obj, u32, *mut Obj) -> Hresult = slot(decoder.0, DECODER_GET_FRAME);
        if get_frame(decoder.0, 0, &mut frame.0) < 0 || frame.0.is_null() {
            return Err(WicError::NoFrame);
        }

        let mut orientation = 1;
        {
            let mut q = Com(null_mut());
            let reader: unsafe extern "system" fn(Obj, *mut Obj) -> Hresult = slot(frame.0, FRAME_GET_METADATA_QUERY_READER);
            if reader(frame.0, &mut q.0) >= 0 && !q.0.is_null() {
                let mut v = PropVariant { vt: 0, reserved: [0; 3], ui_val: 0, rest: [0; 14] };
                let name: Vec<u16> = "System.Photo.Orientation\0".encode_utf16().collect();
                let by_name: unsafe extern "system" fn(Obj, *const u16, *mut PropVariant) -> Hresult = slot(q.0, QUERY_GET_METADATA_BY_NAME);
                if by_name(q.0, name.as_ptr(), &mut v) >= 0 && v.vt == VT_UI2 {
                    orientation = v.ui_val as i32;
                }
                PropVariantClear(&mut v);
            }
        }

        // fitted first, when asked: the scaler over the frame
        let mut scaler = Com(null_mut());
        if fit > 0 {
            let (mut fw, mut fh) = (0u32, 0u32);
            let frame_size: unsafe extern "system" fn(Obj, *mut u32, *mut u32) -> Hresult = slot(frame.0, SOURCE_GET_SIZE);
            if frame_size(frame.0, &mut fw, &mut fh) >= 0 && fw > 0 && fh > 0 {
                let k = (fit as f64 / fw.max(fh) as f64).min(1.0);
                let (tw, th) = (((fw as f64 * k + 0.5) as u32).max(1), ((fh as f64 * k + 0.5) as u32).max(1));
                let make: unsafe extern "system" fn(Obj, *mut Obj) -> Hresult = slot(factory.0, FACTORY_CREATE_BITMAP_SCALER);
                if (tw != fw || th != fh) && make(factory.0, &mut scaler.0) >= 0 && !scaler.0.is_null() {
                    let init: unsafe extern "system" fn(Obj, Obj, u32, u32, i32) -> Hresult = slot(scaler.0, SCALER_INITIALIZE);
                    if init(scaler.0, frame.0, tw, th, WIC_INTERPOLATION_FANT) < 0 {
                        scaler = Com(null_mut());
                    }
                }
            }
        }
        let source = if scaler.0.is_null() { frame.0 } else { scaler.0 };
        let mut src = Com(null_mut());
        if WICConvertBitmapSource(&GUID_WIC_PIXEL_FORMAT_32BPP_RGBA, source, &mut src.0) < 0 || src.0.is_null() {
            return Err(WicError::NoPixels);
        }
        let (mut w, mut h) = (0u32, 0u32);
        let get_size: unsafe extern "system" fn(Obj, *mut u32, *mut u32) -> Hresult = slot(src.0, SOURCE_GET_SIZE);
        if get_size(src.0, &mut w, &mut h) < 0 || w == 0 || h == 0 || w as u64 * h as u64 > max_pixels {
            return Err(WicError::BadSize);
        }
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        let copy: unsafe extern "system" fn(Obj, *const c_void, u32, u32, *mut u8) -> Hresult = slot(src.0, SOURCE_COPY_PIXELS);
        if copy(src.0, null(), w * 4, rgba.len() as u32, rgba.as_mut_ptr()) < 0 {
            return Err(WicError::NoPixels);
        }
        Ok(WicPicture { rgba, width: w, height: h, orientation })
    }
}
