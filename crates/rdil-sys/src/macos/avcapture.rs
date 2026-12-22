//! The camera's one picture and the TCC permissions (DIL's dil_platform_macos.mm, "The
//! camera" and "Permissions"). AVFoundation and CoreMedia are opened at run time, the first
//! time either is needed, so an app that never asks does not load them; CoreBluetooth's
//! authorization is read the same way.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::dl::Library;
use super::objc::{self, BlockDescriptor, GlobalBlock, Id, Imp, Sel, msg, ns_string, sel};
use core::ffi::{CStr, c_void};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// What a TCC permission is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Camera,
    Microphone,
}

struct Libs {
    _av: Library,
    sample_image: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
}

fn libs() -> Option<&'static Libs> {
    static L: OnceLock<Option<Libs>> = OnceLock::new();
    L.get_or_init(|| {
        let av = Library::open(&[c"/System/Library/Frameworks/AVFoundation.framework/AVFoundation"])?;
        let cm = Library::open(&[c"/System/Library/Frameworks/CoreMedia.framework/CoreMedia"])?;
        let f = cm.symbol(c"CMSampleBufferGetImageBuffer")?;
        // CoreMedia stays loaded: AVFoundation needs it, and the function is kept
        core::mem::forget(cm);
        Some(Libs { _av: av, sample_image: unsafe { core::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> *mut c_void>(f) } })
    })
    .as_ref()
}

fn media_type(m: Media) -> Id {
    // AVMediaTypeVideo and AVMediaTypeAudio are these strings
    ns_string(if m == Media::Camera { "vide" } else { "soun" })
}

/// Whether the app's Info.plist has `key` (a usage string TCC needs before it asks).
pub fn has_usage(key: &str) -> bool {
    let _pool = objc::Pool::new();
    let b: Id = msg!(Id; objc::class(c"NSBundle"), "mainBundle");
    let v: Id = msg!(Id; b, "objectForInfoDictionaryKey:", ns_string(key) => Id);
    !v.is_null()
}

/// AVAuthorizationStatus is Authorized.
pub fn authorized(m: Media) -> bool {
    if libs().is_none() {
        return false;
    }
    let _pool = objc::Pool::new();
    msg!(isize; objc::class(c"AVCaptureDevice"), "authorizationStatusForMediaType:", media_type(m) => Id) == 3
}

static ASKED: Mutex<Option<fn(bool)>> = Mutex::new(None);

extern "C" fn on_access(_block: Id, granted: objc::Bool) {
    let f = *ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = f {
        f(objc::is(granted));
    }
}

static ACCESS_DESC: BlockDescriptor = BlockDescriptor::new(c"v@?B");
static ACCESS_BLOCK: GlobalBlock = GlobalBlock::new(on_access as *const c_void, &ACCESS_DESC);

/// Asks the person for `m` (the system asks once; after, the answer stands); `done` hears it
/// on a queue of the system's.
pub fn request_access(m: Media, done: fn(bool)) {
    if libs().is_none() {
        done(false);
        return;
    }
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(done);
    let _pool = objc::Pool::new();
    let _: () = msg!((); objc::class(c"AVCaptureDevice"), "requestAccessForMediaType:completionHandler:", media_type(m) => Id, ACCESS_BLOCK.as_id() => Id);
}

fn bluetooth() -> Option<Library> {
    Library::open(&[c"/System/Library/Frameworks/CoreBluetooth.framework/CoreBluetooth"])
}

/// CBManager.authorization: 0 not asked, 3 allowed (macOS 10.15 and later).
pub fn bluetooth_authorization() -> i32 {
    static LIB: OnceLock<Option<Library>> = OnceLock::new();
    if LIB.get_or_init(bluetooth).is_none() {
        return 0;
    }
    let c = objc::class(c"CBManager");
    if c.is_null() {
        return 3;
    }
    msg!(isize; c, "authorization") as i32
}

/// Makes a central manager once, which is what has CoreBluetooth ask the person.
pub fn bluetooth_prompt() {
    static MADE: OnceLock<usize> = OnceLock::new();
    MADE.get_or_init(|| {
        let Some(l) = bluetooth() else { return 0 };
        core::mem::forget(l);
        let _pool = objc::Pool::new();
        let a: Id = msg!(Id; objc::class(c"CBCentralManager"), "alloc");
        // CBCentralManagerOptionShowPowerAlertKey: NO
        let k = ns_string("kCBInitOptionShowPowerAlert");
        let no: Id = msg!(Id; objc::class(c"NSNumber"), "numberWithBool:", objc::NO => objc::Bool);
        let opts: Id = msg!(Id; objc::class(c"NSDictionary"), "dictionaryWithObject:forKey:", no => Id, k => Id);
        let m: Id = msg!(Id; a, "initWithDelegate:queue:options:", core::ptr::null_mut::<c_void>() => Id, core::ptr::null_mut::<c_void>() => Id, opts => Id);
        m as usize
    });
}

// ---- one picture ----

struct Grab {
    rgba: Vec<u8>,
    w: usize,
    h: usize,
    first: Option<Instant>,
    frames: u32,
    done: bool,
}

static GRAB: Mutex<Option<Grab>> = Mutex::new(None);
static GOT: Condvar = Condvar::new();

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferLockBaseAddress(b: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(b: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferGetWidth(b: *mut c_void) -> usize;
    fn CVPixelBufferGetHeight(b: *mut c_void) -> usize;
    fn CVPixelBufferGetBytesPerRow(b: *mut c_void) -> usize;
    fn CVPixelBufferGetBaseAddress(b: *mut c_void) -> *const u8;
}

#[link(name = "System")]
unsafe extern "C" {
    fn dispatch_queue_create(label: *const core::ffi::c_char, attr: *mut c_void) -> *mut c_void;
    fn dispatch_sync_f(q: *mut c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_release(o: *mut c_void);
}

extern "C" fn nothing(_: *mut c_void) {}

extern "C" fn on_frame(_this: Id, _sel: Sel, _out: Id, sample: *mut c_void, _conn: Id) {
    let Some(l) = libs() else { return };
    let mut g = GRAB.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = g.as_mut().filter(|s| !s.done) else { return };
    let img = unsafe { (l.sample_image)(sample) };
    if img.is_null() {
        return;
    }
    let first = *st.first.get_or_insert_with(Instant::now);
    st.frames += 1;
    // a second of frames for the exposure to settle (twenty at most); the last is the picture
    if first.elapsed() < Duration::from_millis(900) && st.frames < 20 {
        return;
    }
    unsafe {
        CVPixelBufferLockBaseAddress(img, 1);
        let (w, h, row) = (CVPixelBufferGetWidth(img), CVPixelBufferGetHeight(img), CVPixelBufferGetBytesPerRow(img));
        let base = CVPixelBufferGetBaseAddress(img);
        st.rgba = vec![0; w * h * 4];
        if !base.is_null() {
            for y in 0..h {
                let s = core::slice::from_raw_parts(base.add(y * row), w * 4);
                for (d, p) in st.rgba[y * w * 4..(y + 1) * w * 4].as_chunks_mut::<4>().0.iter_mut().zip(s.as_chunks::<4>().0) {
                    *d = [p[2], p[1], p[0], 255]; // BGRA -> RGBA
                }
            }
        }
        CVPixelBufferUnlockBaseAddress(img, 1);
        st.w = w;
        st.h = h;
    }
    st.done = true;
    GOT.notify_all();
}

fn grabber_class() -> objc::Class {
    static C: OnceLock<usize> = OnceLock::new();
    *C.get_or_init(|| {
        static MARK: u8 = 0;
        let name = std::ffi::CString::new(format!("RdilFrameGrabber_{:x}", core::ptr::from_ref(&MARK) as usize)).unwrap_or_default();
        match objc::ClassBuilder::new(&name, c"NSObject") {
            Some(mut b) => {
                unsafe { b.add(sel!("captureOutput:didOutputSampleBuffer:fromConnection:"), core::mem::transmute::<*const (), Imp>(on_frame as *const ()), c"v@:@^v@") };
                b.register() as usize
            }
            None => objc::class(&name) as usize,
        }
    }) as objc::Class
}

/// A new object of `cls`, released when the Obj goes.
fn alloc_init(cls: &CStr) -> objc::Obj {
    objc::new_object(cls)
}

/// One picture from the default camera (a second of frames first), RGBA; or why not.
/// Blocks up to five seconds: call it off the main thread.
pub fn capture_frame() -> Result<(Vec<u8>, usize, usize), String> {
    if libs().is_none() {
        return Err("AVFoundation is not there".into());
    }
    let _pool = objc::Pool::new();
    let dev: Id = msg!(Id; objc::class(c"AVCaptureDevice"), "defaultDeviceWithMediaType:", media_type(Media::Camera) => Id);
    if dev.is_null() {
        return Err("there is no camera".into());
    }
    let mut err: Id = core::ptr::null_mut();
    let input: Id = msg!(Id; objc::class(c"AVCaptureDeviceInput"), "deviceInputWithDevice:error:", dev => Id, &mut err => *mut Id);
    if input.is_null() {
        return Err("the camera could not be opened (is it in use, or blocked in System Settings > Privacy & Security > Camera?)".into());
    }
    let session_obj = alloc_init(c"AVCaptureSession");
    let session = session_obj.id();
    let _: () = msg!((); session, "setSessionPreset:", ns_string("AVCaptureSessionPresetHigh") => Id);
    let out_obj = alloc_init(c"AVCaptureVideoDataOutput");
    let out = out_obj.id();
    // kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA
    let fmt: Id = msg!(Id; objc::class(c"NSNumber"), "numberWithUnsignedInt:", u32::from_be_bytes(*b"BGRA") => u32);
    let settings: Id = msg!(Id; objc::class(c"NSDictionary"), "dictionaryWithObject:forKey:", fmt => Id, ns_string("PixelFormatType") => Id);
    let _: () = msg!((); out, "setVideoSettings:", settings => Id);
    let a: Id = msg!(Id; grabber_class(), "alloc");
    let grabber: Id = msg!(Id; a, "init");
    let q = unsafe { dispatch_queue_create(c"rdil.camera".as_ptr(), core::ptr::null_mut()) };
    *GRAB.lock().unwrap_or_else(|e| e.into_inner()) = Some(Grab { rgba: Vec::new(), w: 0, h: 0, first: None, frames: 0, done: false });
    let _: () = msg!((); out, "setSampleBufferDelegate:queue:", grabber => Id, q => *mut c_void);
    let ok_in: objc::Bool = msg!(objc::Bool; session, "canAddInput:", input => Id);
    let ok_out: objc::Bool = msg!(objc::Bool; session, "canAddOutput:", out => Id);
    let result = if !objc::is(ok_in) || !objc::is(ok_out) {
        Err("the camera could not be set up".to_string())
    } else {
        let _: () = msg!((); session, "addInput:", input => Id);
        let _: () = msg!((); session, "addOutput:", out => Id);
        let _: () = msg!((); session, "startRunning");
        let g = GRAB.lock().unwrap_or_else(|e| e.into_inner());
        let (g, _) = GOT.wait_timeout_while(g, Duration::from_secs(5), |g| g.as_ref().is_some_and(|s| !s.done)).unwrap_or_else(|e| e.into_inner());
        drop(g);
        let _: () = msg!((); session, "stopRunning");
        let _: () = msg!((); out, "setSampleBufferDelegate:queue:", core::ptr::null_mut::<c_void>() => Id, core::ptr::null_mut::<c_void>() => *mut c_void);
        // whatever the queue still had runs before the picture is taken
        unsafe { dispatch_sync_f(q, core::ptr::null_mut(), nothing) };
        match GRAB.lock().unwrap_or_else(|e| e.into_inner()).take() {
            Some(s) if s.done && !s.rgba.is_empty() => Ok((s.rgba, s.w, s.h)),
            _ => Err("the camera gave no picture".to_string()),
        }
    };
    GRAB.lock().unwrap_or_else(|e| e.into_inner()).take();
    objc::release(grabber);
    drop(out_obj);
    drop(session_obj);
    unsafe { dispatch_release(q) };
    result
}
