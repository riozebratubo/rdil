//! AAudio streams (DIL's dil_audio_aaudio.cpp), for rdil-audio on Android 8.0 and later:
//! libaaudio.so opened at run time; float samples; the usage (media or alarm) said to the
//! system on Android 9+; a device that goes away (headphones out) followed by opening
//! the stream again on a thread of its own.

use super::ndk::library_symbol;
use crate::audio_io::{Callbacks, Granted, Latency};
use core::ffi::{c_char, c_void};
use core::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

type Stream = *mut c_void;
type Builder = *mut c_void;
type DataCb = unsafe extern "C" fn(Stream, *mut c_void, *mut c_void, i32) -> i32;
type ErrorCb = unsafe extern "C" fn(Stream, *mut c_void, i32);

const OK: i32 = 0;
const DIRECTION_OUTPUT: i32 = 0;
const DIRECTION_INPUT: i32 = 1;
const FORMAT_PCM_FLOAT: i32 = 2;
const SHARING_SHARED: i32 = 1;
const PERF_NONE: i32 = 10;
const PERF_POWER_SAVING: i32 = 11;
const PERF_LOW_LATENCY: i32 = 12;
const USAGE_MEDIA: i32 = 1;
const USAGE_ALARM: i32 = 4;
const CONTENT_MUSIC: i32 = 2;
const CONTENT_SONIFICATION: i32 = 4;
const INPUT_PRESET_GENERIC: i32 = 1;
const CALLBACK_CONTINUE: i32 = 0;
const ERROR_DISCONNECTED: i32 = -899;
const CLOCK_MONOTONIC: i32 = 1;

struct Api {
    create_builder: unsafe extern "C" fn(*mut Builder) -> i32,
    set_direction: unsafe extern "C" fn(Builder, i32),
    set_sample_rate: unsafe extern "C" fn(Builder, i32),
    set_channel_count: unsafe extern "C" fn(Builder, i32),
    set_format: unsafe extern "C" fn(Builder, i32),
    set_sharing_mode: unsafe extern "C" fn(Builder, i32),
    set_performance_mode: unsafe extern "C" fn(Builder, i32),
    set_data_callback: unsafe extern "C" fn(Builder, DataCb, *mut c_void),
    set_error_callback: unsafe extern "C" fn(Builder, ErrorCb, *mut c_void),
    /// 28 on, else None
    set_usage: Option<unsafe extern "C" fn(Builder, i32)>,
    set_content_type: Option<unsafe extern "C" fn(Builder, i32)>,
    set_input_preset: Option<unsafe extern "C" fn(Builder, i32)>,
    open_stream: unsafe extern "C" fn(Builder, *mut Stream) -> i32,
    builder_delete: unsafe extern "C" fn(Builder) -> i32,
    request_start: unsafe extern "C" fn(Stream) -> i32,
    request_stop: unsafe extern "C" fn(Stream) -> i32,
    close: unsafe extern "C" fn(Stream) -> i32,
    get_sample_rate: unsafe extern "C" fn(Stream) -> i32,
    get_channel_count: unsafe extern "C" fn(Stream) -> i32,
    get_frames_per_burst: unsafe extern "C" fn(Stream) -> i32,
    get_buffer_size: unsafe extern "C" fn(Stream) -> i32,
    set_buffer_size: unsafe extern "C" fn(Stream, i32) -> i32,
    get_xrun_count: unsafe extern "C" fn(Stream) -> i32,
    get_format: unsafe extern "C" fn(Stream) -> i32,
    get_frames_written: unsafe extern "C" fn(Stream) -> i64,
    get_frames_read: unsafe extern "C" fn(Stream) -> i64,
    get_timestamp: unsafe extern "C" fn(Stream, i32, *mut i64, *mut i64) -> i32,
    result_text: unsafe extern "C" fn(i32) -> *const c_char,
}

fn api() -> Option<&'static Api> {
    static A: OnceLock<Option<Api>> = OnceLock::new();
    A.get_or_init(|| {
        macro_rules! req {
            ($n:literal) => {
                // SAFETY: AAudio's documented function of the field's type.
                unsafe { core::mem::transmute::<*mut c_void, _>(library_symbol(c"libaaudio.so", $n)?) }
            };
        }
        macro_rules! opt {
            ($n:literal) => {
                // SAFETY: as req!.
                library_symbol(c"libaaudio.so", $n).map(|p| unsafe { core::mem::transmute::<*mut c_void, _>(p) })
            };
        }
        Some(Api {
            create_builder: req!(c"AAudio_createStreamBuilder"),
            set_direction: req!(c"AAudioStreamBuilder_setDirection"),
            set_sample_rate: req!(c"AAudioStreamBuilder_setSampleRate"),
            set_channel_count: req!(c"AAudioStreamBuilder_setChannelCount"),
            set_format: req!(c"AAudioStreamBuilder_setFormat"),
            set_sharing_mode: req!(c"AAudioStreamBuilder_setSharingMode"),
            set_performance_mode: req!(c"AAudioStreamBuilder_setPerformanceMode"),
            set_data_callback: req!(c"AAudioStreamBuilder_setDataCallback"),
            set_error_callback: req!(c"AAudioStreamBuilder_setErrorCallback"),
            set_usage: opt!(c"AAudioStreamBuilder_setUsage"),
            set_content_type: opt!(c"AAudioStreamBuilder_setContentType"),
            set_input_preset: opt!(c"AAudioStreamBuilder_setInputPreset"),
            open_stream: req!(c"AAudioStreamBuilder_openStream"),
            builder_delete: req!(c"AAudioStreamBuilder_delete"),
            request_start: req!(c"AAudioStream_requestStart"),
            request_stop: req!(c"AAudioStream_requestStop"),
            close: req!(c"AAudioStream_close"),
            get_sample_rate: req!(c"AAudioStream_getSampleRate"),
            get_channel_count: req!(c"AAudioStream_getChannelCount"),
            get_frames_per_burst: req!(c"AAudioStream_getFramesPerBurst"),
            get_buffer_size: req!(c"AAudioStream_getBufferSizeInFrames"),
            set_buffer_size: req!(c"AAudioStream_setBufferSizeInFrames"),
            get_xrun_count: req!(c"AAudioStream_getXRunCount"),
            get_format: req!(c"AAudioStream_getFormat"),
            get_frames_written: req!(c"AAudioStream_getFramesWritten"),
            get_frames_read: req!(c"AAudioStream_getFramesRead"),
            get_timestamp: req!(c"AAudioStream_getTimestamp"),
            result_text: req!(c"AAudio_convertResultToText"),
        })
    })
    .as_ref()
}

/// Whether this device has AAudio (Android 8.0 and later).
pub fn available() -> bool {
    api().is_some()
}

fn text(r: i32) -> String {
    let Some(a) = api() else { return format!("error {r}") };
    // SAFETY: AAudio's static strings.
    unsafe {
        let p = (a.result_text)(r);
        if p.is_null() { format!("error {r}") } else { core::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() }
    }
}

fn now_ns() -> i64 {
    // CLOCK_MONOTONIC, the clock of AAudio's timestamps
    (super::ndk::now_seconds() * 1e9) as i64
}

/// What the stream's thread and the device share.
struct Core {
    input: bool,
    /// the open stream's channels: what the callback reads, without the state's lock (a
    /// close made under it waits for the callback)
    stream_channels: std::sync::atomic::AtomicI32,
    rate: i32,
    channels: i32,
    latency: Latency,
    usage_alarm: bool,
    cb: Mutex<Callbacks>,
    /// the stream (a pointer as usize), its numbers, xruns of closed streams, running
    state: Mutex<(usize, Granted, u64, bool)>,
    closing: AtomicBool,
    reopening: AtomicBool,
    reopener: Mutex<Option<std::thread::JoinHandle<()>>>,
}

unsafe extern "C" fn on_data(_s: Stream, user: *mut c_void, data: *mut c_void, frames: i32) -> i32 {
    // SAFETY: `user` is the Core the stream was opened with (alive while the stream is);
    // `data` holds `frames` frames of the stream's channels.
    unsafe {
        let c = &*(user as *const Core);
        let ch = c.stream_channels.load(Ordering::Acquire).max(1) as usize;
        let n = frames.max(0) as usize;
        if let Ok(mut cb) = c.cb.try_lock() {
            if c.input {
                if let Some(f) = cb.capture.as_mut() {
                    f(core::slice::from_raw_parts(data as *const f32, n * ch), n, ch);
                }
            } else if let Some(f) = cb.render.as_mut() {
                f(core::slice::from_raw_parts_mut(data as *mut f32, n * ch), n, ch);
            }
        } else if !c.input {
            core::slice::from_raw_parts_mut(data as *mut f32, n * ch).fill(0.0);
        }
    }
    CALLBACK_CONTINUE
}

unsafe extern "C" fn on_error(_s: Stream, user: *mut c_void, err: i32) {
    if err != ERROR_DISCONNECTED {
        return;
    }
    // SAFETY: as on_data.
    let c = unsafe { &*(user as *const Core) };
    if c.closing.load(Ordering::Acquire) || c.reopening.swap(true, Ordering::AcqRel) {
        return;
    }
    let p = user as usize;
    let mut r = c.reopener.lock().unwrap_or_else(|e| e.into_inner());
    // a finished earlier reopen
    drop(r.take());
    *r = std::thread::Builder::new()
        .name("rdil-audio-reopen".into())
        .spawn(move || {
            // SAFETY: the Device joins this thread before its Core goes.
            let c = unsafe { &*(p as *const Core) };
            c.reopen();
        })
        .ok();
}

impl Core {
    fn close_stream(&self, st: &mut (usize, Granted, u64, bool)) {
        let Some(a) = api() else { return };
        if st.0 == 0 {
            return;
        }
        let s = st.0 as Stream;
        // SAFETY: the stream this opened, closed once.
        unsafe {
            st.2 += (a.get_xrun_count)(s).max(0) as u64;
            (a.request_stop)(s);
            (a.close)(s);
        }
        st.0 = 0;
    }

    fn open_stream(&self, st: &mut (usize, Granted, u64, bool)) -> Result<(), String> {
        let a = api().ok_or("no AAudio")?;
        let mut b: Builder = null_mut();
        // SAFETY: the builder made here, deleted below; the callbacks' user is this Core,
        // which outlives the stream.
        unsafe {
            let r = (a.create_builder)(&mut b);
            if r != OK {
                return Err(format!("AAudio_createStreamBuilder: {}", text(r)));
            }
            (a.set_direction)(b, if self.input { DIRECTION_INPUT } else { DIRECTION_OUTPUT });
            if self.rate > 0 {
                (a.set_sample_rate)(b, self.rate);
            }
            (a.set_channel_count)(b, if self.channels == 1 { 1 } else { 2 });
            (a.set_format)(b, FORMAT_PCM_FLOAT);
            (a.set_sharing_mode)(b, SHARING_SHARED);
            (a.set_performance_mode)(
                b,
                match self.latency {
                    Latency::Low => PERF_LOW_LATENCY,
                    Latency::PowerSaving => PERF_POWER_SAVING,
                    Latency::Normal => PERF_NONE,
                },
            );
            if self.input {
                if let Some(f) = a.set_input_preset {
                    f(b, INPUT_PRESET_GENERIC);
                }
            } else {
                if let Some(f) = a.set_usage {
                    f(b, if self.usage_alarm { USAGE_ALARM } else { USAGE_MEDIA });
                }
                if let Some(f) = a.set_content_type {
                    f(b, if self.usage_alarm { CONTENT_SONIFICATION } else { CONTENT_MUSIC });
                }
            }
            let me = self as *const Core as *mut c_void;
            (a.set_data_callback)(b, on_data, me);
            (a.set_error_callback)(b, on_error, me);
            let mut s: Stream = null_mut();
            let r = (a.open_stream)(b, &mut s);
            (a.builder_delete)(b);
            if r != OK || s.is_null() {
                return Err(format!("{}{}", if self.input { "could not open the microphone: " } else { "could not open the audio output: " }, text(r)));
            }
            st.0 = s as usize;
            if (a.get_format)(s) != FORMAT_PCM_FLOAT {
                self.close_stream(st);
                return Err("the audio device would not take float samples".into());
            }
            let burst = (a.get_frames_per_burst)(s);
            if self.latency == Latency::Low && burst > 0 {
                (a.set_buffer_size)(s, burst * 2);
            }
            let rate = (a.get_sample_rate)(s);
            let buf = (a.get_buffer_size)(s);
            let ch = (a.get_channel_count)(s);
            self.stream_channels.store(ch, Ordering::Release);
            st.1 = Granted { sample_rate: rate, channels: ch, buffer_frames: burst, latency_ms: if rate > 0 { 1000.0 * f64::from(buf) / f64::from(rate) } else { 0.0 } };
        }
        Ok(())
    }

    fn start_stream(&self, st: &mut (usize, Granted, u64, bool)) -> Result<(), String> {
        let a = api().ok_or("no AAudio")?;
        // SAFETY: the open stream.
        let r = unsafe { (a.request_start)(st.0 as Stream) };
        if r != OK {
            self.close_stream(st);
            return Err(format!("AAudioStream_requestStart: {}", text(r)));
        }
        Ok(())
    }

    fn reopen(&self) {
        for _ in 0..50 {
            if self.closing.load(Ordering::Acquire) {
                break;
            }
            {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                self.close_stream(&mut st);
                let running = st.3;
                if self.open_stream(&mut st).is_ok() && (!running || self.start_stream(&mut st).is_ok()) {
                    let g = st.1;
                    drop(st);
                    if let Some(m) = self.cb.lock().unwrap_or_else(|e| e.into_inner()).moved.as_mut() {
                        m(g);
                    }
                    self.reopening.store(false, Ordering::Release);
                    return;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        self.reopening.store(false, Ordering::Release);
    }
}

/// One open stream; closed when it goes.
pub struct Device {
    core: Arc<Core>,
}

// SAFETY: the stream pointer is used under the state lock; AAudio's calls are thread-safe.
unsafe impl Send for Core {}
// SAFETY: as above.
unsafe impl Sync for Core {}

impl Device {
    /// Opens the default output (or `input`) device, started.
    pub fn open(input: bool, rate: i32, channels: i32, latency: Latency, usage_alarm: bool, cb: Callbacks) -> Result<Device, String> {
        if api().is_none() {
            return Err("no AAudio on this device (Android 8.0 and later)".into());
        }
        let core = Arc::new(Core { input, stream_channels: std::sync::atomic::AtomicI32::new(0), rate, channels, latency, usage_alarm, cb: Mutex::new(cb), state: Mutex::new((0, Granted::default(), 0, true)), closing: AtomicBool::new(false), reopening: AtomicBool::new(false), reopener: Mutex::new(None) });
        {
            let mut st = core.state.lock().unwrap_or_else(|e| e.into_inner());
            core.open_stream(&mut st)?;
            core.start_stream(&mut st)?;
        }
        Ok(Device { core })
    }

    pub fn granted(&self) -> Granted {
        let st = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = st.1;
        if let (Some(a), true) = (api(), st.0 != 0) {
            let s = st.0 as Stream;
            let (mut pos, mut at) = (0i64, 0i64);
            // SAFETY: the open stream, under the state lock.
            unsafe {
                if (a.get_timestamp)(s, CLOCK_MONOTONIC, &mut pos, &mut at) == OK && g.sample_rate > 0 {
                    let mine = if self.core.input { (a.get_frames_read)(s) } else { (a.get_frames_written)(s) };
                    let hw = (if self.core.input { pos - mine } else { mine - pos }) as f64 * 1000.0 / f64::from(g.sample_rate);
                    let age = (now_ns() - at) as f64 / 1e6;
                    g.latency_ms = (if self.core.input { hw + age } else { hw - age }).max(0.0);
                }
            }
        }
        g
    }

    pub fn start(&self) {
        let mut st = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        st.3 = true;
        if let (Some(a), true) = (api(), st.0 != 0) {
            // SAFETY: the open stream.
            unsafe { (a.request_start)(st.0 as Stream) };
        }
    }

    pub fn stop(&self) {
        let mut st = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        st.3 = false;
        if let (Some(a), true) = (api(), st.0 != 0) {
            // SAFETY: the open stream.
            unsafe { (a.request_stop)(st.0 as Stream) };
        }
    }

    pub fn glitches(&self) -> u64 {
        let st = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the open stream.
        st.2 + if let (Some(a), true) = (api(), st.0 != 0) { unsafe { (a.get_xrun_count)(st.0 as Stream).max(0) as u64 } } else { 0 }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.core.closing.store(true, Ordering::Release);
        let t = self.core.reopener.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(t) = t {
            let _ = t.join();
        }
        let mut st = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        self.core.close_stream(&mut st);
    }
}
