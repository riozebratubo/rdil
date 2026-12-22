//! A picture from the first camera through Media Foundation (DIL's dil_platform_win32.cpp
//! capture_frame; R18, CAMERA).
//!
//! CameraCaptureUI does not run in a plain desktop process (it needs a packaged app's
//! window), so the picture is taken the way a program without a viewfinder takes one: the
//! first camera that is not an infrared one, a second of frames for its exposure to
//! settle, then the last frame. Called on a worker thread: it takes a second.

use crate::com::{Com, Guid, Hresult, Obj, slot};
use crate::winrt::g;
use core::ffi::c_void;
use core::ptr::null_mut;

#[link(name = "mfplat")]
unsafe extern "system" {
    fn MFStartup(version: u32, flags: u32) -> Hresult;
    fn MFShutdown() -> Hresult;
    fn MFCreateAttributes(out: *mut Obj, size: u32) -> Hresult;
    fn MFCreateMediaType(out: *mut Obj) -> Hresult;
}

#[link(name = "mf")]
unsafe extern "system" {
    fn MFEnumDeviceSources(attrs: Obj, out: *mut *mut Obj, count: *mut u32) -> Hresult;
}

#[link(name = "mfreadwrite")]
unsafe extern "system" {
    fn MFCreateSourceReaderFromMediaSource(source: Obj, attrs: Obj, out: *mut Obj) -> Hresult;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> Hresult;
    fn CoUninitialize();
    fn CoTaskMemFree(p: *mut c_void);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTickCount64() -> u64;
}

const MF_VERSION: u32 = 0x0002_0070;
const MFSTARTUP_LITE: u32 = 1;
const FIRST_VIDEO_STREAM: u32 = 0xFFFF_FFFC;
const READERF_ERROR: u32 = 1;

const SOURCE_TYPE: Guid = g(0xc60ac5fe, 0x252a, 0x478f, [0xa0, 0xef, 0xbc, 0x8f, 0xa5, 0xf7, 0xca, 0xd3]);
const SOURCE_TYPE_VIDCAP: Guid = g(0x8ac3587a, 0x4ae7, 0x42d8, [0x99, 0xe0, 0x0a, 0x60, 0x13, 0xee, 0xf9, 0x0f]);
const FRIENDLY_NAME: Guid = g(0x60d0e559, 0x52f8, 0x4fa2, [0xbb, 0xce, 0xac, 0xdb, 0x34, 0xa8, 0xec, 0x01]);
const ENABLE_VIDEO_PROCESSING: Guid = g(0xfb394f3d, 0xccf1, 0x42ee, [0xbb, 0xb3, 0xf9, 0xb8, 0x45, 0xd5, 0x68, 0x1d]);
const MT_MAJOR_TYPE: Guid = g(0x48eba18e, 0xf8c9, 0x4687, [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f]);
const MT_SUBTYPE: Guid = g(0xf7e34c9a, 0x42e8, 0x4714, [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5]);
const MT_FRAME_SIZE: Guid = g(0x1652c33d, 0xd6b2, 0x4012, [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d]);
const MT_DEFAULT_STRIDE: Guid = g(0x644b4e48, 0x1e02, 0x4516, [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6]);
const MEDIATYPE_VIDEO: Guid = g(0x73646976, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
/// MFVideoFormat_RGB32: D3DFMT_X8R8G8B8 (22) in the media-type GUID
const FORMAT_RGB32: Guid = g(0x0000_0016, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
const IID_MEDIA_SOURCE: Guid = g(0x279a808d, 0xaec7, 0x40c8, [0x9c, 0x6b, 0xa6, 0xb4, 0x92, 0xc7, 0x8a, 0x66]);

// IMFAttributes' slots (IMFActivate, IMFMediaType and IMFSample start with them)
const GET_UINT32: usize = 7;
const GET_UINT64: usize = 8;
const GET_ALLOCATED_STRING: usize = 13;
const SET_UINT32: usize = 21;
const SET_GUID: usize = 24;
const ACTIVATE_OBJECT: usize = 33;
const CONVERT_TO_CONTIGUOUS: usize = 41;
const READER_GET_CURRENT_TYPE: usize = 6;
const READER_SET_CURRENT_TYPE: usize = 7;
const READER_READ_SAMPLE: usize = 9;
const SOURCE_SHUTDOWN: usize = 12;

fn set_guid(c: &Com, key: &Guid, v: &Guid) -> bool {
    // SAFETY: IMFAttributes::SetGUID (key, value).
    unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *const Guid) -> Hresult>(c.0, SET_GUID)(c.0, key, v) >= 0 }
}

fn set_u32(c: &Com, key: &Guid, v: u32) -> bool {
    // SAFETY: IMFAttributes::SetUINT32 (key, value).
    unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, u32) -> Hresult>(c.0, SET_UINT32)(c.0, key, v) >= 0 }
}

fn get_u32(c: &Com, key: &Guid) -> Option<u32> {
    let mut v = 0u32;
    // SAFETY: IMFAttributes::GetUINT32 (key, *value).
    (unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut u32) -> Hresult>(c.0, GET_UINT32)(c.0, key, &mut v) } >= 0).then_some(v)
}

fn get_u64(c: &Com, key: &Guid) -> Option<u64> {
    let mut v = 0u64;
    // SAFETY: IMFAttributes::GetUINT64 (key, *value).
    (unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut u64) -> Hresult>(c.0, GET_UINT64)(c.0, key, &mut v) } >= 0).then_some(v)
}

fn get_string(c: &Com, key: &Guid) -> String {
    let mut p: *mut u16 = null_mut();
    let mut n = 0u32;
    // SAFETY: IMFAttributes::GetAllocatedString (key, *LPWSTR, *len): CoTaskMem the caller frees.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut *mut u16, *mut u32) -> Hresult>(c.0, GET_ALLOCATED_STRING)(c.0, key, &mut p, &mut n) };
    if hr < 0 || p.is_null() {
        return String::new();
    }
    // SAFETY: `n` characters at `p`, freed once read.
    let s = String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n as usize) });
    // SAFETY: the string the call gave, CoTaskMem, freed once.
    unsafe { CoTaskMemFree(p.cast()) };
    s
}

fn attributes() -> Option<Com> {
    let mut a = null_mut();
    // SAFETY: writes one IMFAttributes or nothing.
    let hr = unsafe { MFCreateAttributes(&mut a, 1) };
    Com::made(hr, a).ok()
}

/// What a capture gives back: RGBA, straight, `w * h * 4` bytes.
pub struct Frame {
    pub rgba: Vec<u8>,
    pub width: i32,
    pub height: i32,
    /// what the camera search said (each camera seen, which was skipped), for the log
    pub notes: Vec<String>,
}

/// The first camera's picture, or why there is none.
pub fn capture_frame() -> Result<Frame, String> {
    // SAFETY: plain calls; balanced below.
    let own_co = unsafe { CoInitializeEx(null_mut(), 0) } >= 0;
    // SAFETY: a plain call; MFShutdown below for every successful start.
    if unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) } < 0 {
        if own_co {
            // SAFETY: balances this thread's own CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
        return Err("Media Foundation would not start".into());
    }
    let r = capture();
    // SAFETY: as above.
    unsafe {
        MFShutdown();
        if own_co {
            CoUninitialize();
        }
    }
    r
}

fn capture() -> Result<Frame, String> {
    let mut notes = Vec::new();
    let attrs = attributes().ok_or("there is no camera")?;
    set_guid(&attrs, &SOURCE_TYPE, &SOURCE_TYPE_VIDCAP);
    let mut list: *mut Obj = null_mut();
    let mut count = 0u32;
    // SAFETY: writes an array of `count` IMFActivate the caller releases and frees.
    let hr = unsafe { MFEnumDeviceSources(attrs.0, &mut list, &mut count) };
    if hr < 0 || list.is_null() || count == 0 {
        return Err("there is no camera".into());
    }
    // SAFETY: `count` references, each released when its Com goes; the array freed here.
    let devices: Vec<Com> = (0..count as usize).map(|i| Com(unsafe { *list.add(i) })).collect();
    // SAFETY: the array the call allocated, freed once (its references are the Coms now).
    unsafe { CoTaskMemFree(list.cast()) };

    // The first camera that is not an infrared one (Windows Hello's sensor is listed beside
    // the webcam and gives a dark picture).
    let mut pick = 0;
    for (i, d) in devices.iter().enumerate() {
        let name = get_string(d, &FRIENDLY_NAME);
        let ir = name.contains("IR ") || name.contains("Infrared") || name.contains(" IR");
        notes.push(format!("camera {i}: {name}{}", if ir { " (infrared, skipped)" } else { "" }));
        if !ir {
            pick = i;
            break;
        }
    }
    let mut src = null_mut();
    // SAFETY: IMFActivate::ActivateObject (riid, **ppv).
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(devices[pick].0, ACTIVATE_OBJECT)(devices[pick].0, &IID_MEDIA_SOURCE, &mut src) };
    let source = Com::made(hr, src).map_err(|_| "the camera could not be opened (is it in use, or blocked in Settings > Privacy > Camera?)".to_string())?;
    let r = read(&source, notes);
    // SAFETY: IMFMediaSource::Shutdown.
    unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(source.0, SOURCE_SHUTDOWN)(source.0) };
    r
}

fn read(source: &Com, notes: Vec<String>) -> Result<Frame, String> {
    let busy = || "the camera could not be opened (is it in use, or blocked in Settings > Privacy > Camera?)".to_string();
    let ra = attributes().ok_or_else(busy)?;
    set_u32(&ra, &ENABLE_VIDEO_PROCESSING, 1); // any format -> RGB32
    let mut r = null_mut();
    // SAFETY: writes one IMFSourceReader or nothing.
    let hr = unsafe { MFCreateSourceReaderFromMediaSource(source.0, ra.0, &mut r) };
    let reader = Com::made(hr, r).map_err(|_| busy())?;
    let mut t = null_mut();
    // SAFETY: writes one IMFMediaType or nothing.
    let hr = unsafe { MFCreateMediaType(&mut t) };
    let ty = Com::made(hr, t).map_err(|_| busy())?;
    set_guid(&ty, &MT_MAJOR_TYPE, &MEDIATYPE_VIDEO);
    set_guid(&ty, &MT_SUBTYPE, &FORMAT_RGB32);
    // SAFETY: IMFSourceReader::SetCurrentMediaType (stream, reserved, type).
    if unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut u32, Obj) -> Hresult>(reader.0, READER_SET_CURRENT_TYPE)(reader.0, FIRST_VIDEO_STREAM, null_mut(), ty.0) } < 0 {
        return Err(busy());
    }
    let mut now = null_mut();
    // SAFETY: IMFSourceReader::GetCurrentMediaType (stream, **type).
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut Obj) -> Hresult>(reader.0, READER_GET_CURRENT_TYPE)(reader.0, FIRST_VIDEO_STREAM, &mut now) };
    let now = Com::made(hr, now).ok();
    let size = now.as_ref().and_then(|n| get_u64(n, &MT_FRAME_SIZE)).unwrap_or(0);
    let (fw, fh) = ((size >> 32) as u32, size as u32);
    let stride = now.as_ref().and_then(|n| get_u32(n, &MT_DEFAULT_STRIDE)).map_or(fw as i64 * 4, |s| s as i32 as i64);

    // A second of frames, or sixty, for the exposure to settle; the last is the picture.
    // SAFETY: plain calls.
    let t0 = unsafe { GetTickCount64() };
    let mut last: Option<Com> = None;
    for _ in 0..60 {
        // SAFETY: a plain query.
        if unsafe { GetTickCount64() } - t0 >= 4000 {
            break;
        }
        let mut flags = 0u32;
        let mut s = null_mut();
        // SAFETY: IMFSourceReader::ReadSample (stream, control, *actual, *flags, *time, **sample).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, u32, u32, *mut u32, *mut u32, *mut i64, *mut Obj) -> Hresult>(reader.0, READER_READ_SAMPLE)(reader.0, FIRST_VIDEO_STREAM, 0, null_mut(), &mut flags, null_mut(), &mut s) };
        if hr < 0 || flags & READERF_ERROR != 0 {
            break;
        }
        if !s.is_null() {
            last = Some(Com(s));
        }
        // SAFETY: a plain query.
        if last.is_some() && unsafe { GetTickCount64() } - t0 > 900 {
            break;
        }
    }
    let (Some(last), true) = (last, fw > 0 && fh > 0) else { return Err("the camera gave no picture".into()) };
    let mut b = null_mut();
    // SAFETY: IMFSample::ConvertToContiguousBuffer (**buffer).
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut Obj) -> Hresult>(last.0, CONVERT_TO_CONTIGUOUS)(last.0, &mut b) };
    let buf = Com::made(hr, b).map_err(|_| "the camera gave no picture".to_string())?;
    let mut data: *mut u8 = null_mut();
    let mut len = 0u32;
    // SAFETY: IMFMediaBuffer::Lock (**data, *max, *current); Unlock below.
    if unsafe { slot::<unsafe extern "system" fn(Obj, *mut *mut u8, *mut u32, *mut u32) -> Hresult>(buf.0, 3)(buf.0, &mut data, null_mut(), &mut len) } < 0 || data.is_null() {
        return Err("the camera gave no picture".into());
    }
    // SAFETY: IMFMediaBuffer::Unlock (slot 4) on the live buffer, after its Lock.
    let unlock = || unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(buf.0, 4)(buf.0) };
    // What the buffer holds, against what the copy reads: a stride narrower than a row, or a
    // buffer shorter than its rows, is refused (DIL review 2026-11-05f).
    let row = stride.unsigned_abs();
    if row < fw as u64 * 4 || row * fh as u64 > len as u64 {
        unlock();
        return Err("the camera's picture is smaller than its format says".into());
    }
    let (w, h) = (fw as usize, fh as usize);
    let mut rgba = vec![0u8; w * h * 4];
    // SAFETY: `len` bytes at `data` while locked; every row read is inside them (checked).
    let src = unsafe { core::slice::from_raw_parts(data, len as usize) };
    // RGB32 is BGRX; a positive stride is top-down, a negative one bottom-up.
    for y in 0..h {
        let sy = if stride < 0 { h - 1 - y } else { y };
        let s = &src[sy * row as usize..sy * row as usize + w * 4];
        let d = &mut rgba[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            d[x * 4] = s[x * 4 + 2];
            d[x * 4 + 1] = s[x * 4 + 1];
            d[x * 4 + 2] = s[x * 4];
            d[x * 4 + 3] = 255;
        }
    }
    unlock();
    Ok(Frame { rgba, width: w as i32, height: h as i32, notes })
}
