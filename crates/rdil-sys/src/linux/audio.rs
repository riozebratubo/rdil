//! Sound out and in on Linux (DIL's dil_audio_linux.cpp): PipeWire if its daemon answers,
//! else PulseAudio (which a PipeWire system also serves, through pipewire-pulse), else
//! ALSA's "default" device. All three are opened at run time (dl.rs), so a machine without
//! one still starts and simply tries the next.
//!
//! Always 32-bit float, interleaved, at 48000 Hz unless another rate was asked for: the
//! servers convert. PipeWire and PulseAudio follow the default device themselves; ALSA's
//! "default" is whatever the system's configuration says. The callbacks run on the
//! library's own thread (ALSA: one of ours).

use crate::audio_io::{Callbacks, Granted, Latency};
use core::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use core::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Bytes in a sample.
const SAMPLE: usize = 4;

#[derive(Clone, Copy, Debug)]
struct Want {
    input: bool,
    rate: i32,
    ch: usize,
    /// what the latency asked for comes to
    frames: i32,
}

/// What the sound thread reads. Shared, not owned, by a device: one kept back while another
/// is tried has the same callbacks (see [`Device::open`]).
struct Heard {
    cb: Mutex<Callbacks>,
    glitches: AtomicU64,
}

impl Heard {
    /// Fills `out`; silence when nothing renders.
    fn render(&self, out: &mut [f32], ch: usize) {
        if let Ok(mut cb) = self.cb.try_lock()
            && let Some(f) = cb.render.as_mut()
        {
            return f(out, out.len() / ch, ch);
        }
        out.fill(0.0);
    }

    fn capture(&self, samples: &[f32], ch: usize) {
        if let Ok(mut cb) = self.cb.try_lock()
            && let Some(f) = cb.capture.as_mut()
        {
            f(samples, samples.len() / ch, ch);
        }
    }

    fn glitch(&self) {
        self.glitches.fetch_add(1, Ordering::Relaxed);
    }
}

//-----------------------------------------------------------------------------
// PipeWire
//-----------------------------------------------------------------------------

mod pw {
    use super::*;

    super::super::dl::library! {
        struct PipeWire = ["libpipewire-0.3.so.0"] {
            fn pw_init(*mut c_int, *mut *mut *mut c_char);
            fn pw_get_library_version() -> *const c_char;
            fn pw_thread_loop_new(*const c_char, *const c_void) -> *mut c_void;
            fn pw_thread_loop_destroy(*mut c_void);
            fn pw_thread_loop_start(*mut c_void) -> c_int;
            fn pw_thread_loop_stop(*mut c_void);
            fn pw_thread_loop_lock(*mut c_void);
            fn pw_thread_loop_unlock(*mut c_void);
            fn pw_thread_loop_get_loop(*mut c_void) -> *mut c_void;
            fn pw_properties_new_string(*const c_char) -> *mut c_void;
            fn pw_stream_new_simple(*mut c_void, *const c_char, *mut c_void, *const Events, *mut c_void) -> *mut c_void;
            fn pw_stream_destroy(*mut c_void);
            fn pw_stream_connect(*mut c_void, c_int, u32, c_int, *const *const u64, u32) -> c_int;
            fn pw_stream_dequeue_buffer(*mut c_void) -> *mut PwBuffer;
            fn pw_stream_queue_buffer(*mut c_void, *mut PwBuffer) -> c_int;
            fn pw_stream_set_active(*mut c_void, bool) -> c_int;
        }
    }

    /// struct pw_stream_events, version 2; None where nothing is heard.
    #[repr(C)]
    struct Events {
        version: u32,
        destroy: Option<unsafe extern "C" fn(*mut c_void)>,
        state_changed: Option<unsafe extern "C" fn(*mut c_void, c_int, c_int, *const c_char)>,
        control_info: Option<unsafe extern "C" fn(*mut c_void, u32, *const c_void)>,
        io_changed: Option<unsafe extern "C" fn(*mut c_void, u32, *mut c_void, u32)>,
        param_changed: Option<unsafe extern "C" fn(*mut c_void, u32, *const c_void)>,
        add_buffer: Option<unsafe extern "C" fn(*mut c_void, *mut PwBuffer)>,
        remove_buffer: Option<unsafe extern "C" fn(*mut c_void, *mut PwBuffer)>,
        process: Option<unsafe extern "C" fn(*mut c_void)>,
        drained: Option<unsafe extern "C" fn(*mut c_void)>,
        command: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
        trigger_done: Option<unsafe extern "C" fn(*mut c_void)>,
    }

    #[repr(C)]
    struct PwBuffer {
        buffer: *mut SpaBuffer,
        user_data: *mut c_void,
        size: u64,
        /// the frames a playback stream should give: only there from 0.3.49 on
        requested: u64,
    }

    #[repr(C)]
    struct SpaBuffer {
        n_metas: u32,
        n_datas: u32,
        metas: *mut c_void,
        datas: *mut SpaData,
    }

    #[repr(C)]
    struct SpaData {
        kind: u32,
        flags: u32,
        fd: i64,
        map_offset: u32,
        max_size: u32,
        data: *mut c_void,
        chunk: *mut SpaChunk,
    }

    #[repr(C)]
    struct SpaChunk {
        offset: u32,
        size: u32,
        stride: i32,
        flags: i32,
    }

    const STATE_ERROR: i32 = -1;
    const STATE_UNCONNECTED: i32 = 0;
    const STATE_CONNECTING: i32 = 1;
    const STATE_PAUSED: i32 = 2;
    const STATE_STREAMING: i32 = 3;
    const ID_ANY: u32 = u32::MAX;
    /// AUTOCONNECT | MAP_BUFFERS | RT_PROCESS
    const FLAGS: c_int = 1 | 1 << 2 | 1 << 4;

    /// What PipeWire's threads are handed.
    struct Core {
        want: Want,
        heard: Arc<Heard>,
        stream: std::sync::atomic::AtomicPtr<c_void>,
        state: AtomicI32,
        /// pw_buffer has `requested`
        says_frames: bool,
        events: Events,
    }

    pub(super) struct Device {
        lib: &'static PipeWire,
        thread: *mut c_void,
        stream: *mut c_void,
        core: Box<Core>,
    }

    // SAFETY: the stream is used under its thread loop's lock, the Core's fields are atomic,
    // behind a lock or never written again.
    unsafe impl Send for Device {}

    pub(super) fn there() -> bool {
        PipeWire::get().is_some()
    }

    /// "0.3.48" -> (0, 3, 48)
    pub(super) fn version_of(text: &str) -> (u32, u32, u32) {
        let mut n = text.split('.').map(|p| p.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0));
        (n.next().unwrap_or(0), n.next().unwrap_or(0), n.next().unwrap_or(0))
    }

    /// The format offered, as an SPA pod (spa_format_audio_raw_build, which is inline in its
    /// header): an Object of type Format with one property each for what is said.
    pub(super) fn format_pod(rate: i32, ch: usize) -> Vec<u64> {
        const TYPE_ID: u32 = 3;
        const TYPE_INT: u32 = 4;
        const TYPE_ARRAY: u32 = 13;
        const TYPE_OBJECT: u32 = 15;
        const OBJECT_FORMAT: u32 = 0x40003;
        const PARAM_ENUM_FORMAT: u32 = 3;
        let mut body = vec![OBJECT_FORMAT, PARAM_ENUM_FORMAT];
        let mut prop = |key: u32, kind: u32, value: &[u32]| {
            body.extend([key, 0, value.len() as u32 * 4, kind]);
            body.extend(value);
            if value.len() % 2 == 1 {
                body.push(0); // every value is padded to 8 bytes
            }
        };
        prop(1, TYPE_ID, &[1]); // mediaType audio
        prop(2, TYPE_ID, &[1]); // mediaSubtype raw
        prop(0x10001, TYPE_ID, &[0x11B]); // F32_LE
        prop(0x10003, TYPE_INT, &[rate as u32]);
        prop(0x10004, TYPE_INT, &[ch as u32]);
        // positions: an array of Ids, FL and FR or MONO
        prop(0x10005, TYPE_ARRAY, if ch == 2 { &[4, TYPE_ID, 3, 4] } else { &[4, TYPE_ID, 2] });
        let mut words = vec![body.len() as u32 * 4, TYPE_OBJECT];
        words.extend(body);
        words.as_chunks::<2>().0.iter().map(|w| u64::from_ne_bytes([w[0].to_ne_bytes(), w[1].to_ne_bytes()].concat().try_into().expect("eight bytes"))).collect()
    }

    unsafe extern "C" fn on_state(user: *mut c_void, _old: c_int, state: c_int, _error: *const c_char) {
        // SAFETY: `user` is the Core, alive until the stream is destroyed.
        unsafe { &*(user as *const Core) }.state.store(state, Ordering::Release);
    }

    unsafe extern "C" fn on_process(user: *mut c_void) {
        let Some(lib) = PipeWire::get() else { return };
        // SAFETY: `user` is the Core, alive until the stream is destroyed; the buffer is ours
        // between dequeue and queue, its first plane mapped (MAP_BUFFERS) for `max_size`
        // bytes of the one format offered, interleaved floats.
        unsafe {
            let c = &*(user as *const Core);
            let stream = c.stream.load(Ordering::Acquire);
            if stream.is_null() {
                return;
            }
            let b = (lib.pw_stream_dequeue_buffer)(stream);
            if b.is_null() {
                return;
            }
            let buf = &*(*b).buffer;
            if buf.n_datas > 0 && !(*buf.datas).data.is_null() {
                let d = &*buf.datas;
                let chunk = &mut *d.chunk;
                let stride = SAMPLE * c.want.ch;
                let room = d.max_size as usize;
                if c.want.input {
                    let off = if chunk.offset < d.max_size { chunk.offset as usize } else { 0 };
                    let n = (chunk.size as usize).min(room - off) / stride;
                    if n > 0 {
                        c.heard.capture(core::slice::from_raw_parts((d.data as *const u8).add(off) as *const f32, n * c.want.ch), c.want.ch);
                    }
                } else {
                    let asked = if c.says_frames && (*b).requested > 0 { (*b).requested as usize } else { c.want.frames as usize };
                    let n = asked.min(room / stride);
                    c.heard.render(core::slice::from_raw_parts_mut(d.data as *mut f32, n * c.want.ch), c.want.ch);
                    (chunk.offset, chunk.stride, chunk.size) = (0, stride as i32, (n * stride) as u32);
                }
            }
            (lib.pw_stream_queue_buffer)(stream, b);
        }
    }

    impl Device {
        pub fn open(want: Want, heard: &Arc<Heard>) -> Result<Device, String> {
            let lib = PipeWire::get().ok_or("no PipeWire")?;
            // SAFETY: plain calls in the order the library asks for; everything handed to it
            // is copied, or lives in the Core until Drop has destroyed the stream.
            unsafe {
                (lib.pw_init)(null_mut(), null_mut());
                let says_frames = {
                    let v = (lib.pw_get_library_version)();
                    !v.is_null() && version_of(&core::ffi::CStr::from_ptr(v).to_string_lossy()) >= (0, 3, 49)
                };
                let events = Events { version: 2, destroy: None, state_changed: Some(on_state), control_info: None, io_changed: None, param_changed: None, add_buffer: None, remove_buffer: None, process: Some(on_process), drained: None, command: None, trigger_done: None };
                let core = Box::new(Core { want, heard: heard.clone(), stream: Default::default(), state: AtomicI32::new(STATE_CONNECTING), says_frames, events });
                let thread = (lib.pw_thread_loop_new)(c"dil-audio".as_ptr(), null());
                if thread.is_null() {
                    return Err("pw_thread_loop_new failed".into());
                }
                // from here a failure drops `d`, which takes down what there is
                let mut d = Device { lib, thread, stream: null_mut(), core };
                let props = format!("media.type = Audio media.category = {} media.role = Music node.latency = \"{}/{}\"\0", if want.input { "Capture" } else { "Playback" }, want.frames, want.rate);
                (lib.pw_thread_loop_lock)(thread);
                let props = (lib.pw_properties_new_string)(props.as_ptr() as *const c_char);
                let name = if want.input { c"dil-audio-in" } else { c"dil-audio" };
                d.stream = (lib.pw_stream_new_simple)((lib.pw_thread_loop_get_loop)(thread), name.as_ptr(), props, &d.core.events, &*d.core as *const Core as *mut c_void);
                if d.stream.is_null() {
                    (lib.pw_thread_loop_unlock)(thread);
                    return Err("pw_stream_new_simple failed".into());
                }
                d.core.stream.store(d.stream, Ordering::Release);
                let pod = format_pod(want.rate, want.ch);
                let params = [pod.as_ptr()];
                let r = (lib.pw_stream_connect)(d.stream, if want.input { 0 } else { 1 }, ID_ANY, FLAGS, params.as_ptr(), 1);
                (lib.pw_thread_loop_unlock)(thread);
                if r < 0 || (lib.pw_thread_loop_start)(thread) < 0 {
                    return Err("pw_stream_connect failed".into());
                }
                // no daemon shows as an error state at once; give it a moment to say
                d.wait_while(STATE_CONNECTING, 50);
                if matches!(d.state(), STATE_ERROR | STATE_UNCONNECTED) {
                    return Err("no PipeWire daemon".into());
                }
                Ok(d)
            }
        }

        fn state(&self) -> i32 {
            self.core.state.load(Ordering::Acquire)
        }

        /// Up to `tens` times 10 ms while the stream is in `state`.
        fn wait_while(&self, state: i32, tens: u32) {
            for _ in 0..tens {
                if self.state() != state {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        /// Whether it found something to play to. A daemon that answers need not have any
        /// audio: Ubuntu 22.04 runs PipeWire for screen sharing, with PulseAudio as the
        /// sound server, and a stream there sits PAUSED for ever.
        pub fn linked(&self) -> bool {
            self.wait_while(STATE_PAUSED, 40);
            self.state() == STATE_STREAMING
        }

        pub fn granted(&self) -> Granted {
            let w = self.core.want;
            Granted { sample_rate: w.rate, channels: w.ch as i32, buffer_frames: w.frames, latency_ms: 2000.0 * f64::from(w.frames) / f64::from(w.rate) }
        }

        pub fn set_active(&self, on: bool) {
            // SAFETY: the open stream, under its loop's lock.
            unsafe {
                (self.lib.pw_thread_loop_lock)(self.thread);
                (self.lib.pw_stream_set_active)(self.stream, on);
                (self.lib.pw_thread_loop_unlock)(self.thread);
            }
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            // SAFETY: the loop's thread is gone once stop() returns, and the stream once
            // destroyed calls nothing more, so the Core outlives the last call into it.
            unsafe {
                (self.lib.pw_thread_loop_stop)(self.thread);
                if !self.stream.is_null() {
                    (self.lib.pw_stream_destroy)(self.stream);
                }
                (self.lib.pw_thread_loop_destroy)(self.thread);
            }
        }
    }
}

//-----------------------------------------------------------------------------
// PulseAudio
//-----------------------------------------------------------------------------

mod pulse {
    use super::*;

    type Notify = unsafe extern "C" fn(*mut c_void, *mut c_void);
    type Request = unsafe extern "C" fn(*mut c_void, usize, *mut c_void);

    super::super::dl::library! {
        struct Pulse = ["libpulse.so.0"] {
            fn pa_threaded_mainloop_new() -> *mut c_void;
            fn pa_threaded_mainloop_get_api(*mut c_void) -> *mut c_void;
            fn pa_threaded_mainloop_start(*mut c_void) -> c_int;
            fn pa_threaded_mainloop_stop(*mut c_void);
            fn pa_threaded_mainloop_free(*mut c_void);
            fn pa_threaded_mainloop_lock(*mut c_void);
            fn pa_threaded_mainloop_unlock(*mut c_void);
            fn pa_threaded_mainloop_wait(*mut c_void);
            fn pa_threaded_mainloop_signal(*mut c_void, c_int);
            fn pa_context_new(*mut c_void, *const c_char) -> *mut c_void;
            fn pa_context_set_state_callback(*mut c_void, Option<Notify>, *mut c_void);
            fn pa_context_connect(*mut c_void, *const c_char, c_int, *const c_void) -> c_int;
            fn pa_context_get_state(*mut c_void) -> c_int;
            fn pa_context_disconnect(*mut c_void);
            fn pa_context_unref(*mut c_void);
            fn pa_stream_new(*mut c_void, *const c_char, *const SampleSpec, *const c_void) -> *mut c_void;
            fn pa_stream_set_state_callback(*mut c_void, Option<Notify>, *mut c_void);
            fn pa_stream_set_write_callback(*mut c_void, Option<Request>, *mut c_void);
            fn pa_stream_set_read_callback(*mut c_void, Option<Request>, *mut c_void);
            fn pa_stream_set_underflow_callback(*mut c_void, Option<Notify>, *mut c_void);
            fn pa_stream_connect_playback(*mut c_void, *const c_char, *const BufferAttr, c_int, *const c_void, *mut c_void) -> c_int;
            fn pa_stream_connect_record(*mut c_void, *const c_char, *const BufferAttr, c_int) -> c_int;
            fn pa_stream_begin_write(*mut c_void, *mut *mut c_void, *mut usize) -> c_int;
            fn pa_stream_write(*mut c_void, *const c_void, usize, *const c_void, i64, c_int) -> c_int;
            fn pa_stream_peek(*mut c_void, *mut *const c_void, *mut usize) -> c_int;
            fn pa_stream_drop(*mut c_void) -> c_int;
            fn pa_stream_get_state(*mut c_void) -> c_int;
            fn pa_stream_disconnect(*mut c_void) -> c_int;
            fn pa_stream_unref(*mut c_void);
            fn pa_stream_cork(*mut c_void, c_int, *const c_void, *mut c_void) -> *mut c_void;
            fn pa_operation_unref(*mut c_void);
        }
    }

    #[repr(C)]
    struct SampleSpec {
        format: c_int,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct BufferAttr {
        maxlength: u32,
        tlength: u32,
        prebuf: u32,
        minreq: u32,
        fragsize: u32,
    }

    const CONTEXT_NOAUTOSPAWN: c_int = 1;
    const CONTEXT_READY: c_int = 4;
    const STREAM_READY: c_int = 2;
    const STREAM_ADJUST_LATENCY: c_int = 0x2000;
    const SAMPLE_FLOAT32LE: c_int = 5;
    const SEEK_RELATIVE: c_int = 0;
    /// "the server's own choice"
    const DEFAULT: u32 = u32::MAX;

    struct Core {
        want: Want,
        heard: Arc<Heard>,
        mainloop: *mut c_void,
    }

    pub(super) struct Device {
        lib: &'static Pulse,
        context: *mut c_void,
        stream: *mut c_void,
        core: Box<Core>,
    }

    // SAFETY: everything of the library's is used under its mainloop's lock, or on its
    // thread; the Core is not written after it is made.
    unsafe impl Send for Device {}

    pub(super) fn there() -> bool {
        Pulse::get().is_some()
    }

    /// The context's or the stream's state changed: open() looks again.
    unsafe extern "C" fn on_signal(_of: *mut c_void, user: *mut c_void) {
        if let Some(lib) = Pulse::get() {
            // SAFETY: `user` is the Core, alive while the mainloop runs.
            unsafe { (lib.pa_threaded_mainloop_signal)((*(user as *const Core)).mainloop, 0) };
        }
    }

    unsafe extern "C" fn on_underflow(_stream: *mut c_void, user: *mut c_void) {
        // SAFETY: as on_signal.
        unsafe { &*(user as *const Core) }.heard.glitch();
    }

    unsafe extern "C" fn on_write(stream: *mut c_void, bytes: usize, user: *mut c_void) {
        let Some(lib) = Pulse::get() else { return };
        // SAFETY: `user` as on_signal; the library lends `data` for the bytes it says until
        // they are written, floats as the stream was made.
        unsafe {
            let c = &*(user as *const Core);
            let (mut data, mut bytes) = (null_mut(), bytes);
            if (lib.pa_stream_begin_write)(stream, &mut data, &mut bytes) < 0 || data.is_null() {
                return;
            }
            let n = bytes / (SAMPLE * c.want.ch) * c.want.ch;
            c.heard.render(core::slice::from_raw_parts_mut(data as *mut f32, n), c.want.ch);
            (lib.pa_stream_write)(stream, data, n * SAMPLE, null(), 0, SEEK_RELATIVE);
        }
    }

    unsafe extern "C" fn on_read(stream: *mut c_void, _bytes: usize, user: *mut c_void) {
        let Some(lib) = Pulse::get() else { return };
        // SAFETY: as on_write, for reading, until the fragment is dropped.
        unsafe {
            let c = &*(user as *const Core);
            let (mut data, mut bytes) = (null(), 0usize);
            while (lib.pa_stream_peek)(stream, &mut data, &mut bytes) == 0 && bytes > 0 {
                if data.is_null() {
                    c.heard.glitch(); // a hole in the stream
                } else {
                    let n = bytes / (SAMPLE * c.want.ch) * c.want.ch;
                    c.heard.capture(core::slice::from_raw_parts(data as *const f32, n), c.want.ch);
                }
                (lib.pa_stream_drop)(stream);
            }
        }
    }

    /// The mainloop's lock, for a scope.
    struct Locked<'a>(&'a Pulse, *mut c_void);

    impl<'a> Locked<'a> {
        fn new(lib: &'a Pulse, mainloop: *mut c_void) -> Locked<'a> {
            // SAFETY: a mainloop that is made and not freed.
            unsafe { (lib.pa_threaded_mainloop_lock)(mainloop) };
            Locked(lib, mainloop)
        }

        /// Waits until `state` says `ready`; false when it leaves the good ones (1..=ready).
        fn until(&self, ready: c_int, state: impl Fn() -> c_int) -> bool {
            loop {
                match state() {
                    s if s == ready => return true,
                    s if !(1..=ready).contains(&s) => return false,
                    // SAFETY: the lock is held, as waiting asks.
                    _ => unsafe { (self.0.pa_threaded_mainloop_wait)(self.1) },
                }
            }
        }
    }

    impl Drop for Locked<'_> {
        fn drop(&mut self) {
            // SAFETY: the lock taken in new().
            unsafe { (self.0.pa_threaded_mainloop_unlock)(self.1) };
        }
    }

    impl Device {
        pub fn open(want: Want, heard: &Arc<Heard>) -> Result<Device, String> {
            const NO_SERVER: &str = "no PulseAudio server";
            let lib = Pulse::get().ok_or("no PulseAudio")?;
            // SAFETY: plain calls in the order the library asks for, under its lock once its
            // thread runs; what its callbacks get is the Core, which lives until Drop has
            // stopped that thread.
            unsafe {
                let mainloop = (lib.pa_threaded_mainloop_new)();
                if mainloop.is_null() {
                    return Err("pa_threaded_mainloop_new failed".into());
                }
                // from here a failure drops `d`, which takes down what there is
                let mut d = Device { lib, context: null_mut(), stream: null_mut(), core: Box::new(Core { want, heard: heard.clone(), mainloop }) };
                let user = &*d.core as *const Core as *mut c_void;
                d.context = (lib.pa_context_new)((lib.pa_threaded_mainloop_get_api)(mainloop), c"DIL".as_ptr());
                if d.context.is_null() {
                    return Err("pa_context_new failed".into());
                }
                (lib.pa_context_set_state_callback)(d.context, Some(on_signal), user);
                if (lib.pa_context_connect)(d.context, null(), CONTEXT_NOAUTOSPAWN, null()) < 0 || (lib.pa_threaded_mainloop_start)(mainloop) < 0 {
                    return Err(NO_SERVER.into());
                }
                let locked = Locked::new(lib, mainloop);
                if !locked.until(CONTEXT_READY, || (lib.pa_context_get_state)(d.context)) {
                    drop(locked); // before `d`, which takes the lock itself
                    return Err(NO_SERVER.into());
                }
                let spec = SampleSpec { format: SAMPLE_FLOAT32LE, rate: want.rate as u32, channels: want.ch as u8 };
                let name = if want.input { c"dil-audio-in" } else { c"dil-audio" };
                d.stream = (lib.pa_stream_new)(d.context, name.as_ptr(), &spec, null());
                if d.stream.is_null() {
                    drop(locked);
                    return Err("pa_stream_new failed".into());
                }
                (lib.pa_stream_set_state_callback)(d.stream, Some(on_signal), user);
                let bytes = want.frames as u32 * (SAMPLE * want.ch) as u32;
                let (tlength, fragsize) = if want.input { (DEFAULT, bytes) } else { (bytes, DEFAULT) };
                let attr = BufferAttr { maxlength: DEFAULT, tlength, prebuf: DEFAULT, minreq: DEFAULT, fragsize };
                let r = if want.input {
                    (lib.pa_stream_set_read_callback)(d.stream, Some(on_read), user);
                    (lib.pa_stream_connect_record)(d.stream, null(), &attr, STREAM_ADJUST_LATENCY)
                } else {
                    (lib.pa_stream_set_write_callback)(d.stream, Some(on_write), user);
                    (lib.pa_stream_set_underflow_callback)(d.stream, Some(on_underflow), user);
                    (lib.pa_stream_connect_playback)(d.stream, null(), &attr, STREAM_ADJUST_LATENCY, null(), null_mut())
                };
                let up = r >= 0 && locked.until(STREAM_READY, || (lib.pa_stream_get_state)(d.stream));
                drop(locked);
                if up { Ok(d) } else { Err(if r < 0 { "pa_stream_connect failed" } else { "the PulseAudio stream failed" }.into()) }
            }
        }

        pub fn granted(&self) -> Granted {
            let w = self.core.want;
            Granted { sample_rate: w.rate, channels: w.ch as i32, buffer_frames: w.frames, latency_ms: 1000.0 * f64::from(w.frames) / f64::from(w.rate) }
        }

        pub fn set_active(&self, on: bool) {
            let _locked = Locked::new(self.lib, self.core.mainloop);
            // SAFETY: the open stream, under the lock; the operation is not waited for, only
            // let go.
            unsafe {
                let op = (self.lib.pa_stream_cork)(self.stream, c_int::from(!on), null(), null_mut());
                if !op.is_null() {
                    (self.lib.pa_operation_unref)(op);
                }
            }
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            let (lib, mainloop) = (self.lib, self.core.mainloop);
            let locked = Locked::new(lib, mainloop);
            // SAFETY: what open() made, each let go once, under the lock.
            unsafe {
                if !self.stream.is_null() {
                    (lib.pa_stream_disconnect)(self.stream);
                    (lib.pa_stream_unref)(self.stream);
                }
                if !self.context.is_null() {
                    (lib.pa_context_disconnect)(self.context);
                    (lib.pa_context_unref)(self.context);
                }
            }
            drop(locked);
            // SAFETY: stopped without the lock, as it asks; its thread is gone then, and
            // nothing calls into the Core any more.
            unsafe {
                (lib.pa_threaded_mainloop_stop)(mainloop);
                (lib.pa_threaded_mainloop_free)(mainloop);
            }
        }
    }
}

//-----------------------------------------------------------------------------
// ALSA
//-----------------------------------------------------------------------------

mod alsa {
    use super::*;

    super::super::dl::library! {
        struct Alsa = ["libasound.so.2"] {
            fn snd_pcm_open(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int;
            fn snd_pcm_close(*mut c_void) -> c_int;
            fn snd_pcm_set_params(*mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
            fn snd_pcm_get_params(*mut c_void, *mut c_ulong, *mut c_ulong) -> c_int;
            fn snd_pcm_writei(*mut c_void, *const c_void, c_ulong) -> c_long;
            fn snd_pcm_readi(*mut c_void, *mut c_void, c_ulong) -> c_long;
            fn snd_pcm_recover(*mut c_void, c_int, c_int) -> c_int;
            fn snd_pcm_prepare(*mut c_void) -> c_int;
            fn snd_pcm_drop(*mut c_void) -> c_int;
            fn snd_strerror(c_int) -> *const c_char;
        }
    }

    const FORMAT_FLOAT_LE: c_int = 14;
    const ACCESS_RW_INTERLEAVED: c_int = 3;
    const EPIPE: c_long = 32;

    /// An open PCM; closed when it goes.
    struct Pcm(&'static Alsa, *mut c_void);

    // SAFETY: the handle is used by one thread at a time: open()'s, then the one that plays.
    unsafe impl Send for Pcm {}

    impl Pcm {
        fn check(lib: &Alsa, r: c_int) -> Result<(), String> {
            if r >= 0 {
                return Ok(());
            }
            // SAFETY: strerror answers a static string for any number.
            let why = unsafe { core::ffi::CStr::from_ptr((lib.snd_strerror)(r)) };
            Err(format!("ALSA: {}", why.to_string_lossy()))
        }
    }

    impl Drop for Pcm {
        fn drop(&mut self) {
            // SAFETY: the handle this value holds, once.
            unsafe { (self.0.snd_pcm_close)(self.1) };
        }
    }

    #[derive(Default)]
    struct Flags {
        quit: AtomicBool,
        stopped: AtomicBool,
    }

    pub(super) struct Device {
        flags: Arc<Flags>,
        granted: Granted,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    pub(super) fn there() -> bool {
        Alsa::get().is_some()
    }

    impl Device {
        pub fn open(want: Want, heard: &Arc<Heard>) -> Result<Device, String> {
            let lib = Alsa::get().ok_or("no ALSA")?;
            let mut h = null_mut();
            // SAFETY: a place for the handle, which Pcm then closes.
            Pcm::check(lib, unsafe { (lib.snd_pcm_open)(&mut h, c"default".as_ptr(), c_int::from(want.input), 0) })?;
            let pcm = Pcm(lib, h);
            let latency_us = (2_000_000.0 * f64::from(want.frames) / f64::from(want.rate)) as c_uint;
            // SAFETY: the open handle and plain values.
            Pcm::check(lib, unsafe { (lib.snd_pcm_set_params)(h, FORMAT_FLOAT_LE, ACCESS_RW_INTERLEAVED, want.ch as c_uint, want.rate as c_uint, 1, latency_us) })?;
            let (mut buffer, mut period) = (0, 0);
            // SAFETY: two places to write.
            unsafe { (lib.snd_pcm_get_params)(h, &mut buffer, &mut period) };
            let period = if period > 0 { period as usize } else { want.rate as usize / 100 };
            let granted = Granted { sample_rate: want.rate, channels: want.ch as i32, buffer_frames: period as i32, latency_ms: 1000.0 * buffer as f64 / f64::from(want.rate) };
            let flags = Arc::new(Flags::default());
            let (f, heard) = (flags.clone(), heard.clone());
            let thread = std::thread::Builder::new().name("dil-audio".into()).spawn(move || run(&pcm, want, period, &f, &heard)).map_err(|e| format!("ALSA: no thread: {e}"))?;
            Ok(Device { flags, granted, thread: Some(thread) })
        }

        pub fn granted(&self) -> Granted {
            self.granted
        }

        pub fn set_active(&self, on: bool) {
            self.flags.stopped.store(!on, Ordering::Release);
        }
    }

    fn run(pcm: &Pcm, want: Want, period: usize, flags: &Flags, heard: &Heard) {
        let (lib, h) = (pcm.0, pcm.1);
        let mut buf = vec![0.0f32; period * want.ch];
        let mut was_stopped = false;
        while !flags.quit.load(Ordering::Acquire) {
            let stopped = flags.stopped.load(Ordering::Acquire);
            if stopped != was_stopped {
                was_stopped = stopped;
                // SAFETY: the open handle.
                unsafe { if stopped { (lib.snd_pcm_drop)(h) } else { (lib.snd_pcm_prepare)(h) } };
            }
            if stopped {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            let r = if want.input {
                // SAFETY: a buffer of `period` frames.
                let r = unsafe { (lib.snd_pcm_readi)(h, buf.as_mut_ptr() as *mut c_void, period as c_ulong) };
                if r > 0 {
                    heard.capture(&buf[..r as usize * want.ch], want.ch);
                }
                r
            } else {
                heard.render(&mut buf, want.ch);
                // SAFETY: as above.
                unsafe { (lib.snd_pcm_writei)(h, buf.as_ptr() as *const c_void, period as c_ulong) }
            };
            if r < 0 {
                if r == -EPIPE {
                    heard.glitch();
                }
                // SAFETY: the open handle.
                if unsafe { (lib.snd_pcm_recover)(h, r as c_int, 1) } < 0 {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            self.flags.quit.store(true, Ordering::Release);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

//-----------------------------------------------------------------------------
// The one that answers
//-----------------------------------------------------------------------------

enum Backend {
    PipeWire(pw::Device),
    Pulse(pulse::Device),
    Alsa(alsa::Device),
}

/// One open stream, started; taken down when it goes.
pub struct Device {
    backend: Backend,
    heard: Arc<Heard>,
}

/// Whether the machine has any of the three libraries.
pub fn available() -> bool {
    pw::there() || pulse::there() || alsa::there()
}

impl Device {
    /// Opens the default output (or `input`) at `rate` (0: 48000) with `channels` (1, else 2).
    pub fn open(input: bool, rate: i32, channels: i32, latency: Latency, cb: Callbacks) -> Result<Device, String> {
        let rate = if rate > 0 { rate } else { 48000 };
        let frames = match latency {
            Latency::Low => rate / 200,        // 5 ms
            Latency::PowerSaving => rate / 10, // 100 ms
            Latency::Normal => rate / 50,      // 20 ms
        };
        let want = Want { input, rate, ch: if channels == 1 { 1 } else { 2 }, frames };
        let heard = Arc::new(Heard { cb: Mutex::new(cb), glitches: AtomicU64::new(0) });

        // A PipeWire stream with nothing to play to is kept back: what comes after may do
        // better, and if nothing does, a slow link beats no device. Having done better once,
        // it is not asked again (each open would wait for it).
        static PW_SILENT: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
        let silent = &PW_SILENT[usize::from(input)];
        let mut kept = None;
        let mut why = "no PipeWire, PulseAudio or ALSA on this system".to_string();
        if pw::there() && !silent.load(Ordering::Relaxed) {
            match pw::Device::open(want, &heard) {
                Ok(d) if d.linked() => return Ok(Device { backend: Backend::PipeWire(d), heard }),
                Ok(d) => kept = Some(d),
                Err(e) => why = e,
            }
        }
        for open in [pulse_backend, alsa_backend] {
            match open(want, &heard) {
                Some(Ok(backend)) => {
                    if kept.is_some() {
                        silent.store(true, Ordering::Relaxed);
                    }
                    return Ok(Device { backend, heard });
                }
                Some(Err(e)) => why = e,
                None => {}
            }
        }
        kept.map(|d| Device { backend: Backend::PipeWire(d), heard }).ok_or(why)
    }

    /// Which of the three it plays through.
    pub fn name(&self) -> &'static str {
        match &self.backend {
            Backend::PipeWire(_) => "PipeWire",
            Backend::Pulse(_) => "PulseAudio",
            Backend::Alsa(_) => "ALSA",
        }
    }

    pub fn granted(&self) -> Granted {
        match &self.backend {
            Backend::PipeWire(d) => d.granted(),
            Backend::Pulse(d) => d.granted(),
            Backend::Alsa(d) => d.granted(),
        }
    }

    fn set_active(&self, on: bool) {
        match &self.backend {
            Backend::PipeWire(d) => d.set_active(on),
            Backend::Pulse(d) => d.set_active(on),
            Backend::Alsa(d) => d.set_active(on),
        }
    }

    pub fn start(&self) {
        self.set_active(true);
    }

    pub fn stop(&self) {
        self.set_active(false);
    }

    pub fn glitches(&self) -> u64 {
        self.heard.glitches.load(Ordering::Relaxed)
    }
}

/// None where the library is not there.
fn pulse_backend(want: Want, heard: &Arc<Heard>) -> Option<Result<Backend, String>> {
    pulse::there().then(|| pulse::Device::open(want, heard).map(Backend::Pulse))
}

fn alsa_backend(want: Want, heard: &Arc<Heard>) -> Option<Result<Backend, String>> {
    alsa::there().then(|| alsa::Device::open(want, heard).map(Backend::Alsa))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(pw::version_of("0.3.48"), (0, 3, 48));
        assert_eq!(pw::version_of("1.0.5-rc1"), (1, 0, 5));
        assert!(pw::version_of("1.2") >= (0, 3, 49));
    }

    /// The pod's own sizes add up: a reader walks it by them.
    #[test]
    fn the_format_walks() {
        for ch in [1usize, 2] {
            let words: Vec<u32> = pw::format_pod(44100, ch).iter().flat_map(|w| [(*w & 0xFFFF_FFFF) as u32, (*w >> 32) as u32]).collect();
            assert_eq!(words[0] as usize, (words.len() - 2) * 4);
            assert_eq!(words[1..4], [15, 0x40003, 3]);
            let (mut at, mut keys) = (4, Vec::new());
            while at < words.len() {
                keys.push(words[at]);
                at += 4 + (words[at + 2] as usize).div_ceil(8) * 2;
            }
            assert_eq!(at, words.len());
            assert_eq!(keys, [1, 2, 0x10001, 0x10003, 0x10004, 0x10005]);
        }
    }

    /// Real sound, as far as a machine has any: silence for a moment, on whatever answers.
    #[test]
    fn plays_silence() {
        let heard = Arc::new(AtomicU64::new(0));
        let h = heard.clone();
        let cb = Callbacks {
            render: Some(Box::new(move |out, frames, ch| {
                assert_eq!(out.len(), frames * ch);
                out.fill(0.0);
                h.fetch_add(frames as u64, Ordering::Relaxed);
            })),
            capture: None,
            moved: None,
        };
        match Device::open(false, 0, 2, Latency::Normal, cb) {
            Ok(d) => {
                std::thread::sleep(Duration::from_millis(500));
                println!("{}: {:?}, {} frames in half a second, {} glitches", d.name(), d.granted(), heard.load(Ordering::Relaxed), d.glitches());
                d.stop();
                d.start();
            }
            Err(e) => println!("no sound here: {e}"),
        }
    }
}
