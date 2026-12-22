//! OpenSL ES streams (DIL's dil_audio_opensl.cpp), for rdil-audio on Android 7 (API 24 and
//! 25), which has no AAudio: libOpenSLES.so opened at run time, only with the app's
//! `audio_opensl`.
//!
//! A buffer-queue player (or recorder) of 16-bit PCM, double-buffered: each completed
//! buffer's callback renders (or hands over) the next. 16-bit rather than float because
//! float PCM through SLAndroidDataFormat_PCM_EX is not dependable on the devices old enough
//! to need this.

use super::ndk::library_symbol;
use crate::audio_io::{Callbacks, Granted, Latency};
use core::ffi::{CStr, c_void};
use core::ptr::null;
use std::sync::{Arc, Mutex, MutexGuard};

// ---- SLES/OpenSLES.h and OpenSLES_Android.h: an interface is a pointer to a pointer to its
// table; the entries nothing here calls are `usize`, for their place

type Itf<T> = *const *const T;
type Object = Itf<ObjectVt>;
type Engine = Itf<EngineVt>;
type State = Itf<StateVt>;
type Queue = Itf<QueueVt>;
type Iid = *const c_void;

#[repr(C)]
struct ObjectVt {
    realize: unsafe extern "C" fn(Object, u32) -> u32,
    resume: usize,
    get_state: usize,
    get_interface: unsafe extern "C" fn(Object, Iid, *mut c_void) -> u32,
    register_callback: usize,
    abort: usize,
    destroy: unsafe extern "C" fn(Object),
}

type Create = unsafe extern "C" fn(Engine, *mut Object, *const Ends, *const Ends, u32, *const Iid, *const u32) -> u32;

#[repr(C)]
struct EngineVt {
    create_led: usize,
    create_vibra: usize,
    create_player: Create,
    create_recorder: Create,
    create_midi: usize,
    create_listener: usize,
    create_group: usize,
    create_mix: unsafe extern "C" fn(Engine, *mut Object, u32, *const Iid, *const u32) -> u32,
}

/// SLPlayItf's and SLRecordItf's first entry, which is all that is called of either.
#[repr(C)]
struct StateVt {
    set: unsafe extern "C" fn(State, u32) -> u32,
}

#[repr(C)]
struct QueueVt {
    enqueue: unsafe extern "C" fn(Queue, *const c_void, u32) -> u32,
    clear: unsafe extern "C" fn(Queue) -> u32,
    get_state: usize,
    register: unsafe extern "C" fn(Queue, unsafe extern "C" fn(Queue, *mut c_void), *mut c_void) -> u32,
}

/// SLDataSource and SLDataSink: a locator and a format.
#[repr(C)]
struct Ends {
    locator: *const c_void,
    format: *const c_void,
}

#[repr(C)]
struct QueueLocator {
    kind: u32,
    buffers: u32,
}

#[repr(C)]
struct DeviceLocator {
    kind: u32,
    device_kind: u32,
    id: u32,
    device: Object,
}

#[repr(C)]
struct MixLocator {
    kind: u32,
    mix: Object,
}

#[repr(C)]
struct Pcm {
    kind: u32,
    channels: u32,
    milli_hz: u32,
    bits: u32,
    container: u32,
    mask: u32,
    endian: u32,
}

const SUCCESS: u32 = 0;
const TRUE: u32 = 1;
const LOCATOR_QUEUE: u32 = 0x8000_07BD;
const LOCATOR_DEVICE: u32 = 3;
const LOCATOR_MIX: u32 = 4;
const DEVICE_INPUT: u32 = 1;
const DEFAULT_INPUT: u32 = 0xFFFF_FFFF;
const FORMAT_PCM: u32 = 2;
const LITTLE_ENDIAN: u32 = 2;
const FRONT_LEFT: u32 = 1;
const FRONT_RIGHT: u32 = 2;
const FRONT_CENTER: u32 = 4;
/// SL_PLAYSTATE_* and SL_RECORDSTATE_* are the same numbers.
const STOPPED: u32 = 1;
const RUNNING: u32 = 3;

type CreateEngine = unsafe extern "C" fn(*mut Object, u32, *const c_void, u32, *const Iid, *const u32) -> u32;

const LIB: &CStr = c"libOpenSLES.so";

/// An interface's id: what the library's SL_IID_ variable holds.
fn iid(name: &CStr) -> Option<Iid> {
    // SAFETY: SL_IID_* are variables of type SLInterfaceID, a pointer.
    library_symbol(LIB, name).map(|p| unsafe { *(p as *const Iid) })
}

/// What the callback's thread and the device share.
struct Buffers {
    pcm: [Vec<i16>; 2],
    floats: Vec<f32>,
    next: usize,
    cb: Callbacks,
}

struct Core {
    input: bool,
    frames: usize,
    channels: usize,
    buffers: Mutex<Buffers>,
}

impl Core {
    fn lock(&self) -> MutexGuard<'_, Buffers> {
        self.buffers.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn fill_and_enqueue(&self, q: Queue) {
        let mut g = self.lock();
        let b = &mut *g;
        if let Some(f) = b.cb.render.as_mut() {
            f(&mut b.floats, self.frames, self.channels);
        }
        let pcm = &mut b.pcm[b.next];
        b.next ^= 1;
        for (to, v) in pcm.iter_mut().zip(&b.floats) {
            *to = (v.clamp(-1.0, 1.0) * 32767.0).round_ties_even() as i16;
        }
        enqueue(q, pcm);
    }

    fn take_and_enqueue(&self, q: Queue) {
        let mut g = self.lock();
        let b = &mut *g;
        let pcm = &b.pcm[b.next];
        b.next ^= 1;
        for (to, v) in b.floats.iter_mut().zip(pcm) {
            *to = f32::from(*v) / 32768.0;
        }
        if let Some(f) = b.cb.capture.as_mut() {
            f(&b.floats, self.frames, self.channels);
        }
        enqueue(q, pcm);
    }
}

/// One of the Core's buffers handed to the queue, which reads (or fills) it until its
/// callback comes: the Core outlives the player, and writes a buffer only after that.
fn enqueue(q: Queue, pcm: &[i16]) {
    // SAFETY: a live queue and a buffer of the length said, alive as above.
    unsafe { ((**q).enqueue)(q, pcm.as_ptr().cast(), size_of_val(pcm) as u32) };
}

unsafe extern "C" fn on_buffer(q: Queue, user: *mut c_void) {
    // SAFETY: `user` is the Core the queue was registered with, which outlives it.
    let c = unsafe { &*(user as *const Core) };
    if c.input { c.take_and_enqueue(q) } else { c.fill_and_enqueue(q) }
}

/// One open stream; closed when it goes.
pub struct Device {
    engine: Object,
    mix: Object,
    player: Object,
    state: State,
    queue: Queue,
    granted: Granted,
    core: Arc<Core>,
}

// SAFETY: OpenSL ES's objects may be used from any thread (its default, thread-safe engine);
// what the callback shares is behind the Core's lock.
unsafe impl Send for Device {}

/// Whether this device has the library (every Android does).
pub fn available() -> bool {
    library_symbol(LIB, c"slCreateEngine").is_some()
}

impl Device {
    /// Opens the default output (or `input`) device, started.
    pub fn open(input: bool, rate: i32, channels: i32, latency: Latency, cb: Callbacks) -> Result<Device, String> {
        let no_engine = || "OpenSL ES: no engine".to_string();
        let create = library_symbol(LIB, c"slCreateEngine").ok_or_else(no_engine)?;
        // SAFETY: slCreateEngine's signature.
        let create = unsafe { core::mem::transmute::<*mut c_void, CreateEngine>(create) };
        let (engine_iid, queue_iid) = (iid(c"SL_IID_ENGINE").ok_or_else(no_engine)?, iid(c"SL_IID_ANDROIDSIMPLEBUFFERQUEUE").ok_or_else(no_engine)?);
        let state_iid = iid(if input { c"SL_IID_RECORD" } else { c"SL_IID_PLAY" }).ok_or_else(no_engine)?;

        let rate = if rate > 0 { rate } else { 48000 };
        let channels = if channels == 1 { 1 } else { 2 };
        // 10 ms a buffer (20 with PowerSaving, 5 with Low), two in flight
        let frames = rate
            / match latency {
                Latency::PowerSaving => 50,
                Latency::Low => 200,
                Latency::Normal => 100,
            };
        let samples = (frames * channels) as usize;
        let core = Arc::new(Core {
            input,
            frames: frames as usize,
            channels: channels as usize,
            buffers: Mutex::new(Buffers { pcm: [vec![0; samples], vec![0; samples]], floats: vec![0.0; samples], next: 0, cb }),
        });
        let granted = Granted { sample_rate: rate, channels, buffer_frames: frames, latency_ms: 2000.0 * f64::from(frames) / f64::from(rate) };
        // what is made is let go by its Drop, wherever this stops
        let mut d = Device { engine: null(), mix: null(), player: null(), state: null(), queue: null(), granted, core };

        // SAFETY: the calls as the headers declare them, in their order; every locator and
        // format outlives the call that reads it; each interface is asked of a realized
        // object, and used only when it was given.
        unsafe {
            let mut engine: Engine = null();
            if create(&mut d.engine, 0, null(), 0, null(), null()) != SUCCESS || d.engine.is_null() || ((**d.engine).realize)(d.engine, 0) != SUCCESS || ((**d.engine).get_interface)(d.engine, engine_iid, (&raw mut engine).cast()) != SUCCESS {
                return Err(no_engine());
            }
            let queue = QueueLocator { kind: LOCATOR_QUEUE, buffers: 2 };
            let pcm = Pcm { kind: FORMAT_PCM, channels: channels as u32, milli_hz: rate as u32 * 1000, bits: 16, container: 16, mask: if channels == 1 { FRONT_CENTER } else { FRONT_LEFT | FRONT_RIGHT }, endian: LITTLE_ENDIAN };
            let ours = Ends { locator: (&raw const queue).cast(), format: (&raw const pcm).cast() };
            let (ids, required) = ([queue_iid], [TRUE]);
            let r = if input {
                let dev = DeviceLocator { kind: LOCATOR_DEVICE, device_kind: DEVICE_INPUT, id: DEFAULT_INPUT, device: null() };
                let from = Ends { locator: (&raw const dev).cast(), format: null() };
                ((**engine).create_recorder)(engine, &mut d.player, &from, &ours, 1, ids.as_ptr(), required.as_ptr())
            } else {
                if ((**engine).create_mix)(engine, &mut d.mix, 0, null(), null()) != SUCCESS || ((**d.mix).realize)(d.mix, 0) != SUCCESS {
                    return Err("OpenSL ES: no output mix".into());
                }
                let mix = MixLocator { kind: LOCATOR_MIX, mix: d.mix };
                let to = Ends { locator: (&raw const mix).cast(), format: null() };
                ((**engine).create_player)(engine, &mut d.player, &ours, &to, 1, ids.as_ptr(), required.as_ptr())
            };
            let p = d.player;
            if r != SUCCESS
                || p.is_null()
                || ((**p).realize)(p, 0) != SUCCESS
                || ((**p).get_interface)(p, state_iid, (&raw mut d.state).cast()) != SUCCESS
                || ((**p).get_interface)(p, queue_iid, (&raw mut d.queue).cast()) != SUCCESS
                || ((**d.queue).register)(d.queue, on_buffer, Arc::as_ptr(&d.core).cast_mut().cast()) != SUCCESS
            {
                return Err(if input { "OpenSL ES: could not open the microphone" } else { "OpenSL ES: could not open the output" }.into());
            }
        }
        d.start();
        Ok(d)
    }

    pub fn granted(&self) -> Granted {
        self.granted
    }

    /// Not counted by OpenSL ES.
    pub fn glitches(&self) -> u64 {
        0
    }

    fn set(&self, to: u32) {
        // SAFETY: the interface open() was given, of a live object.
        unsafe { ((**self.state).set)(self.state, to) };
    }

    pub fn start(&self) {
        if self.core.input {
            // The callback reads pcm[next] as the one that finished: after a stop on an odd
            // count it would hand over the buffer still filling and queue it a second time,
            // for the rest of the recording.
            let mut b = self.core.lock();
            b.next = 0;
            b.pcm.iter().for_each(|p| enqueue(self.queue, p));
        } else {
            self.core.fill_and_enqueue(self.queue);
            self.core.fill_and_enqueue(self.queue);
        }
        self.set(RUNNING);
    }

    pub fn stop(&self) {
        self.set(STOPPED);
        // SAFETY: the live queue.
        unsafe { ((**self.queue).clear)(self.queue) };
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // the player first, which waits for a callback under way; the Core goes after
        for o in [&mut self.player, &mut self.mix, &mut self.engine] {
            let o = core::mem::replace(o, null());
            if !o.is_null() {
                // SAFETY: an object made by open(), destroyed once.
                unsafe { ((**o).destroy)(o) };
            }
        }
    }
}

impl core::fmt::Debug for Device {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Device").field("input", &self.core.input).field("granted", &self.granted).finish()
    }
}
