//! Sound out and in on the Mac (DIL's dil_audio_apple.mm, its macOS half): an output
//! AudioUnit. Output is kAudioUnitSubType_DefaultOutput, which follows the default device
//! by itself and converts whatever format it is given; the microphone is a HAL output unit
//! with only its input bus enabled, on the default input device.
//!
//! Always 32-bit float, interleaved, at the device's rate unless one was asked for (the
//! unit converts). The callbacks run on CoreAudio's I/O thread.

// the AudioToolbox wrappers below are one call each through a pointer the library gave
#![allow(clippy::undocumented_unsafe_blocks, clippy::missing_transmute_annotations)]

use crate::audio_io::{Callbacks, Granted, Latency};
use core::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

type AudioUnit = *mut c_void;
type OSStatus = i32;

#[repr(C)]
struct ComponentDescription {
    kind: u32,
    sub_type: u32,
    manufacturer: u32,
    flags: u32,
    flags_mask: u32,
}

#[repr(C)]
#[derive(Default)]
struct StreamBasicDescription {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct AudioBuffer {
    channels: u32,
    size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    count: u32,
    buffers: [AudioBuffer; 1],
}

type RenderProc = unsafe extern "C" fn(*mut c_void, *mut u32, *const c_void, u32, u32, *mut AudioBufferList) -> OSStatus;

#[repr(C)]
struct RenderCallback {
    proc_: RenderProc,
    refcon: *mut c_void,
}

#[repr(C)]
struct PropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

/// AudioToolbox, opened the first time a device is: an app with no sound does not load it.
struct Toolbox {
    _lib: super::dl::Library,
    find_next: unsafe extern "C" fn(*mut c_void, *const ComponentDescription) -> *mut c_void,
    instance_new: unsafe extern "C" fn(*mut c_void, *mut AudioUnit) -> OSStatus,
    instance_dispose: unsafe extern "C" fn(AudioUnit) -> OSStatus,
    set_property: unsafe extern "C" fn(AudioUnit, u32, u32, u32, *const c_void, u32) -> OSStatus,
    get_property: unsafe extern "C" fn(AudioUnit, u32, u32, u32, *mut c_void, *mut u32) -> OSStatus,
    initialize: unsafe extern "C" fn(AudioUnit) -> OSStatus,
    uninitialize: unsafe extern "C" fn(AudioUnit) -> OSStatus,
    start: unsafe extern "C" fn(AudioUnit) -> OSStatus,
    stop: unsafe extern "C" fn(AudioUnit) -> OSStatus,
    render: unsafe extern "C" fn(AudioUnit, *mut u32, *const c_void, u32, u32, *mut AudioBufferList) -> OSStatus,
}

// SAFETY: function pointers into a library kept loaded for the process.
unsafe impl Send for Toolbox {}
// SAFETY: as above.
unsafe impl Sync for Toolbox {}

fn toolbox() -> Option<&'static Toolbox> {
    static T: std::sync::OnceLock<Option<Toolbox>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let lib = super::dl::Library::open(&[c"/System/Library/Frameworks/AudioToolbox.framework/AudioToolbox"])?;
        macro_rules! f {
            ($n:literal) => {
                // SAFETY: the symbol AudioToolbox exports under that name, of the declared type.
                unsafe { core::mem::transmute::<*mut c_void, _>(lib.symbol($n)?) }
            };
        }
        Some(Toolbox {
            find_next: f!(c"AudioComponentFindNext"),
            instance_new: f!(c"AudioComponentInstanceNew"),
            instance_dispose: f!(c"AudioComponentInstanceDispose"),
            set_property: f!(c"AudioUnitSetProperty"),
            get_property: f!(c"AudioUnitGetProperty"),
            initialize: f!(c"AudioUnitInitialize"),
            uninitialize: f!(c"AudioUnitUninitialize"),
            start: f!(c"AudioOutputUnitStart"),
            stop: f!(c"AudioOutputUnitStop"),
            render: f!(c"AudioUnitRender"),
            _lib: lib,
        })
    })
    .as_ref()
}

#[allow(non_snake_case)]
unsafe fn AudioComponentFindNext(after: *mut c_void, d: *const ComponentDescription) -> *mut c_void {
    match toolbox() {
        Some(t) => unsafe { (t.find_next)(after, d) },
        None => core::ptr::null_mut(),
    }
}
#[allow(non_snake_case)]
unsafe fn AudioComponentInstanceNew(c: *mut c_void, out: *mut AudioUnit) -> OSStatus {
    toolbox().map_or(-1, |t| unsafe { (t.instance_new)(c, out) })
}
#[allow(non_snake_case)]
unsafe fn AudioComponentInstanceDispose(u: AudioUnit) -> OSStatus {
    toolbox().map_or(-1, |t| unsafe { (t.instance_dispose)(u) })
}
#[allow(non_snake_case)]
unsafe fn AudioUnitSetProperty(u: AudioUnit, id: u32, scope: u32, el: u32, data: *const c_void, size: u32) -> OSStatus {
    toolbox().map_or(-1, |t| unsafe { (t.set_property)(u, id, scope, el, data, size) })
}
#[allow(non_snake_case)]
unsafe fn AudioUnitGetProperty(u: AudioUnit, id: u32, scope: u32, el: u32, data: *mut c_void, size: *mut u32) -> OSStatus {
    toolbox().map_or(-1, |t| unsafe { (t.get_property)(u, id, scope, el, data, size) })
}
#[allow(non_snake_case)]
unsafe fn AudioUnitInitialize(u: AudioUnit) -> OSStatus {
    toolbox().map_or(-1, |t| unsafe { (t.initialize)(u) })
}
#[allow(non_snake_case)]
unsafe fn AudioUnitUninitialize(u: AudioUnit) -> OSStatus {
    toolbox().map_or(-1, |t| unsafe { (t.uninitialize)(u) })
}
#[allow(non_snake_case)]
unsafe fn AudioOutputUnitStart(u: AudioUnit) -> OSStatus {
    toolbox().map_or(-1, |t| unsafe { (t.start)(u) })
}
#[allow(non_snake_case)]
unsafe fn AudioOutputUnitStop(u: AudioUnit) -> OSStatus {
    toolbox().map_or(-1, |t| unsafe { (t.stop)(u) })
}
#[allow(non_snake_case)]
unsafe fn AudioUnitRender(u: AudioUnit, flags: *mut u32, ts: *const c_void, bus: u32, frames: u32, data: *mut AudioBufferList) -> OSStatus {
    toolbox().map_or(-1, |t| unsafe { (t.render)(u, flags, ts, bus, frames, data) })
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(id: u32, a: *const PropertyAddress, ql: u32, q: *const c_void, n: *mut u32, out: *mut c_void) -> OSStatus;
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    (s[0] as u32) << 24 | (s[1] as u32) << 16 | (s[2] as u32) << 8 | s[3] as u32
}

const TYPE_OUTPUT: u32 = fourcc(b"auou");
const MANUFACTURER_APPLE: u32 = fourcc(b"appl");
const SUB_HAL_OUTPUT: u32 = fourcc(b"ahal");
const SUB_DEFAULT_OUTPUT: u32 = fourcc(b"def ");
const SCOPE_GLOBAL: u32 = 0;
const SCOPE_INPUT: u32 = 1;
const SCOPE_OUTPUT: u32 = 2;
const PROP_STREAM_FORMAT: u32 = 8;
const PROP_MAX_FRAMES: u32 = 14;
const PROP_RENDER_CALLBACK: u32 = 23;
const PROP_CURRENT_DEVICE: u32 = 2000;
const PROP_ENABLE_IO: u32 = 2003;
const PROP_INPUT_CALLBACK: u32 = 2005;
const FORMAT_LINEAR_PCM: u32 = fourcc(b"lpcm");
const FLAG_FLOAT: u32 = 1;
const FLAG_PACKED: u32 = 8;
const HW_DEFAULT_INPUT: u32 = fourcc(b"dIn ");
const HW_DEFAULT_OUTPUT: u32 = fourcc(b"dOut");
const AO_SCOPE_GLOBAL: u32 = fourcc(b"glob");
const SYSTEM_OBJECT: u32 = 1;

/// What the I/O thread reads.
struct Core {
    unit: AudioUnit,
    input: bool,
    ch: usize,
    cb: Mutex<Callbacks>,
    /// the microphone's samples, rendered into before capture hears them
    in_buf: Mutex<Vec<f32>>,
    glitches: AtomicU64,
}

/// One open unit; stopped and disposed when it goes.
pub struct Device {
    core: Box<Core>,
    granted: Granted,
}

// SAFETY: the unit is used from the owner's thread (start/stop/drop) and CoreAudio's I/O
// thread (render), which AudioUnit allows; the rest is behind locks or atomic.
unsafe impl Send for Device {}
// SAFETY: as above.
unsafe impl Sync for Core {}
// SAFETY: as above.
unsafe impl Send for Core {}

unsafe extern "C" fn on_render(refcon: *mut c_void, _flags: *mut u32, _ts: *const c_void, _bus: u32, frames: u32, io: *mut AudioBufferList) -> OSStatus {
    // SAFETY: `refcon` is the Core, alive while the unit is; `io` holds one interleaved
    // buffer of `frames` frames of the format set (float, `ch` channels).
    unsafe {
        let c = &*(refcon as *const Core);
        let b = &(*io).buffers[0];
        let n = (frames as usize * c.ch).min(b.size as usize / 4);
        let out = core::slice::from_raw_parts_mut(b.data as *mut f32, n);
        match c.cb.try_lock() {
            Ok(mut cb) => match cb.render.as_mut() {
                Some(f) => f(out, n / c.ch, c.ch),
                None => out.fill(0.0),
            },
            Err(_) => out.fill(0.0),
        }
    }
    0
}

unsafe extern "C" fn on_input(refcon: *mut c_void, flags: *mut u32, ts: *const c_void, bus: u32, frames: u32, _io: *mut AudioBufferList) -> OSStatus {
    // SAFETY: as on_render; the list points into the Core's buffer, which is big enough
    // (checked) and held locked while the unit renders into it.
    unsafe {
        let c = &*(refcon as *const Core);
        let Ok(mut buf) = c.in_buf.try_lock() else {
            c.glitches.fetch_add(1, Ordering::Relaxed);
            return 0;
        };
        let n = frames as usize * c.ch;
        if n > buf.len() {
            c.glitches.fetch_add(1, Ordering::Relaxed);
            return 0;
        }
        let mut list = AudioBufferList { count: 1, buffers: [AudioBuffer { channels: c.ch as u32, size: (n * 4) as u32, data: buf.as_mut_ptr() as *mut c_void }] };
        if AudioUnitRender(c.unit, flags, ts, bus, frames, &mut list) != 0 {
            c.glitches.fetch_add(1, Ordering::Relaxed);
            return 0;
        }
        if let Ok(mut cb) = c.cb.try_lock()
            && let Some(f) = cb.capture.as_mut()
        {
            f(&buf[..n], frames as usize, c.ch);
        }
    }
    0
}

fn default_device(input: bool) -> u32 {
    let a = PropertyAddress { selector: if input { HW_DEFAULT_INPUT } else { HW_DEFAULT_OUTPUT }, scope: AO_SCOPE_GLOBAL, element: 0 };
    let mut d = 0u32;
    let mut n = 4u32;
    // SAFETY: an AudioObjectID (u32) to write.
    if unsafe { AudioObjectGetPropertyData(SYSTEM_OBJECT, &a, 0, core::ptr::null(), &mut n, &mut d as *mut u32 as *mut c_void) } != 0 {
        return 0;
    }
    d
}

/// Whether the machine has a default output device at all.
pub fn has_output() -> bool {
    default_device(false) != 0
}

fn set<T>(u: AudioUnit, id: u32, scope: u32, el: u32, v: &T) -> bool {
    // SAFETY: a value of the size said.
    unsafe { AudioUnitSetProperty(u, id, scope, el, v as *const T as *const c_void, core::mem::size_of::<T>() as u32) == 0 }
}

fn get<T>(u: AudioUnit, id: u32, scope: u32, el: u32, v: &mut T) -> bool {
    let mut n = core::mem::size_of::<T>() as u32;
    // SAFETY: a buffer of the size said.
    unsafe { AudioUnitGetProperty(u, id, scope, el, v as *mut T as *mut c_void, &mut n) == 0 }
}

impl Device {
    /// Opens the default output (or `input`) device at `rate` (0: the device's) with
    /// `channels` (1, else 2), started.
    pub fn open(input: bool, rate: i32, channels: i32, _latency: Latency, cb: Callbacks) -> Result<Device, String> {
        let d = ComponentDescription { kind: TYPE_OUTPUT, sub_type: if input { SUB_HAL_OUTPUT } else { SUB_DEFAULT_OUTPUT }, manufacturer: MANUFACTURER_APPLE, flags: 0, flags_mask: 0 };
        let mut unit: AudioUnit = core::ptr::null_mut();
        // SAFETY: plain calls; the unit is disposed by Device's drop or below on failure.
        let comp = unsafe { AudioComponentFindNext(core::ptr::null_mut(), &d) };
        // SAFETY: a component found above, and a place for the unit.
        if comp.is_null() || unsafe { AudioComponentInstanceNew(comp, &mut unit) } != 0 || unit.is_null() {
            return Err("no CoreAudio output unit".into());
        }
        let ch: usize = if channels == 1 { 1 } else { 2 };
        // From here a failure drops `dev`, which disposes the unit.
        let mut dev = Device { core: Box::new(Core { unit, input, ch, cb: Mutex::new(cb), in_buf: Mutex::new(Vec::new()), glitches: AtomicU64::new(0) }), granted: Granted::default() };
        let u = unit;

        if input {
            // input on bus 1, output off on bus 0
            if !set(u, PROP_ENABLE_IO, SCOPE_INPUT, 1, &1u32) {
                return Err("the microphone could not be enabled".into());
            }
            set(u, PROP_ENABLE_IO, SCOPE_OUTPUT, 0, &0u32);
            let mic = default_device(true);
            if mic == 0 {
                return Err("no microphone".into());
            }
            set(u, PROP_CURRENT_DEVICE, SCOPE_GLOBAL, 0, &mic);
        }

        // the hardware side's format: its rate is the device's
        let mut hw = StreamBasicDescription::default();
        get(u, PROP_STREAM_FORMAT, if input { SCOPE_INPUT } else { SCOPE_OUTPUT }, if input { 1 } else { 0 }, &mut hw);
        let mut r = if rate > 0 { f64::from(rate) } else { hw.sample_rate };
        if r <= 0.0 {
            r = 48000.0;
        }
        let f = StreamBasicDescription {
            sample_rate: r,
            format_id: FORMAT_LINEAR_PCM,
            format_flags: FLAG_FLOAT | FLAG_PACKED,
            bytes_per_packet: 4 * ch as u32,
            frames_per_packet: 1,
            bytes_per_frame: 4 * ch as u32,
            channels_per_frame: ch as u32,
            bits_per_channel: 32,
            reserved: 0,
        };
        // ours is the app side: the output unit's input scope, the input unit's output scope
        if !set(u, PROP_STREAM_FORMAT, if input { SCOPE_OUTPUT } else { SCOPE_INPUT }, if input { 1 } else { 0 }, &f) {
            return Err("CoreAudio refused float samples".into());
        }

        let refcon = &*dev.core as *const Core as *mut c_void;
        if input {
            set(u, PROP_INPUT_CALLBACK, SCOPE_GLOBAL, 0, &RenderCallback { proc_: on_input, refcon });
        } else {
            set(u, PROP_RENDER_CALLBACK, SCOPE_INPUT, 0, &RenderCallback { proc_: on_render, refcon });
        }

        let mut max_frames = 4096u32;
        get(u, PROP_MAX_FRAMES, SCOPE_GLOBAL, 0, &mut max_frames);
        if max_frames == 0 {
            max_frames = 4096;
        }
        *dev.core.in_buf.lock().unwrap_or_else(|e| e.into_inner()) = vec![0.0; max_frames as usize * ch * 2];

        // SAFETY: the unit, set up above.
        if unsafe { AudioUnitInitialize(u) } != 0 {
            return Err("AudioUnitInitialize failed".into());
        }
        dev.granted = Granted { sample_rate: r as i32, channels: ch as i32, buffer_frames: max_frames as i32, latency_ms: 1000.0 * f64::from(max_frames) / r };
        // SAFETY: as above.
        if unsafe { AudioOutputUnitStart(u) } != 0 {
            return Err("AudioOutputUnitStart failed".into());
        }
        Ok(dev)
    }

    pub fn granted(&self) -> Granted {
        self.granted
    }

    pub fn start(&self) {
        // SAFETY: the open unit.
        unsafe { AudioOutputUnitStart(self.core.unit) };
    }

    pub fn stop(&self) {
        // SAFETY: the open unit.
        unsafe { AudioOutputUnitStop(self.core.unit) };
    }

    pub fn glitches(&self) -> u64 {
        self.core.glitches.load(Ordering::Relaxed)
    }

    /// Whether this is the microphone.
    pub fn is_input(&self) -> bool {
        self.core.input
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let u = self.core.unit;
        if !u.is_null() {
            // SAFETY: the unit this Device made; stopping waits for its I/O callback, so
            // the Core outlives the last call into it.
            unsafe {
                AudioOutputUnitStop(u);
                AudioUnitUninitialize(u);
                AudioComponentInstanceDispose(u);
            }
        }
    }
}
