//! The system's master output volume and mute (DIL's dil_volume_win32.cpp,
//! dil_volume_linux.cpp, dil_volume_macos.mm): the current default output device, asked
//! each call. rdil-volume is the safe front.
//!
//! - Windows: Core Audio, IAudioEndpointVolume of the default console render endpoint
//!   (resolved per call: a new default device is followed without a notifier).
//! - Linux: PulseAudio's default sink (PipeWire answers too), libpulse opened at run time.
//! - macOS: CoreAudio's default output device: its master volume, else channels 1 and 2.
//! - elsewhere: nothing (None / false).

/// 0..100, None when there is no device or it has no volume of its own.
pub fn level() -> Option<i32> {
    imp::level()
}

/// Already clamped to 0..100.
pub fn set_level(percent: i32) -> bool {
    imp::set_level(percent)
}

pub fn muted() -> Option<bool> {
    imp::muted()
}

pub fn set_muted(m: bool) -> bool {
    imp::set_muted(m)
}

pub fn available() -> bool {
    imp::available()
}

#[cfg(windows)]
mod imp {
    use crate::com::{Com, Guid, Hresult, Obj, slot};
    use core::ffi::c_void;
    use core::ptr::{null, null_mut};

    const CLSID_ENUMERATOR: Guid = Guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
    const IID_ENUMERATOR: Guid = Guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);
    const IID_ENDPOINT_VOLUME: Guid = Guid(0x5CDF2C82, 0x841E, 0x4546, [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A]);
    const CLSCTX_ALL: u32 = 0x17;

    /// The default console render endpoint's IAudioEndpointVolume.
    fn endpoint() -> Option<Com> {
        // the thread's apartment, made once for it (DIL's CoInitializeEx per first call)
        thread_local!(static APARTMENT: crate::com::Apartment = crate::com::Apartment::new());
        APARTMENT.with(|_| ());
        let en = Com::create(&CLSID_ENUMERATOR, &IID_ENUMERATOR, false).ok()?;
        let mut d = null_mut();
        // SAFETY: IMMDeviceEnumerator::GetDefaultAudioEndpoint (slot 4): eRender 0, eConsole 0.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, i32, i32, *mut Obj) -> Hresult>(en.0, 4)(en.0, 0, 0, &mut d) };
        let dev = Com::made(hr, d).ok()?;
        let mut v = null_mut();
        // SAFETY: IMMDevice::Activate (slot 3).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, u32, *const c_void, *mut Obj) -> Hresult>(dev.0, 3)(dev.0, &IID_ENDPOINT_VOLUME, CLSCTX_ALL, null(), &mut v) };
        Com::made(hr, v).ok()
    }

    pub fn available() -> bool {
        endpoint().is_some()
    }

    pub fn level() -> Option<i32> {
        let e = endpoint()?;
        let mut v = 0f32;
        // SAFETY: IAudioEndpointVolume::GetMasterVolumeLevelScalar (slot 9).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut f32) -> Hresult>(e.0, 9)(e.0, &mut v) };
        (hr >= 0).then_some((v * 100.0 + 0.5) as i32)
    }

    pub fn set_level(percent: i32) -> bool {
        let Some(e) = endpoint() else { return false };
        // SAFETY: IAudioEndpointVolume::SetMasterVolumeLevelScalar (slot 7), no event context.
        unsafe { slot::<unsafe extern "system" fn(Obj, f32, *const Guid) -> Hresult>(e.0, 7)(e.0, percent as f32 / 100.0, null()) >= 0 }
    }

    pub fn muted() -> Option<bool> {
        let e = endpoint()?;
        let mut m = 0i32;
        // SAFETY: IAudioEndpointVolume::GetMute (slot 15): a BOOL.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut i32) -> Hresult>(e.0, 15)(e.0, &mut m) };
        (hr >= 0).then_some(m != 0)
    }

    pub fn set_muted(m: bool) -> bool {
        let Some(e) = endpoint() else { return false };
        // SAFETY: IAudioEndpointVolume::SetMute (slot 14).
        unsafe { slot::<unsafe extern "system" fn(Obj, i32, *const Guid) -> Hresult>(e.0, 14)(e.0, i32::from(m), null()) >= 0 }
    }
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod imp {
    use crate::linux::dl::Library;
    use core::ffi::{c_char, c_int, c_void};
    use core::ptr::null_mut;
    use std::sync::{Mutex, OnceLock};

    const CHANNELS_MAX: usize = 32;
    const VOLUME_NORM: u32 = 0x10000;
    const CONTEXT_READY: c_int = 4;
    const CONTEXT_FAILED: c_int = 5;
    const CONTEXT_TERMINATED: c_int = 6;
    const CONTEXT_NOAUTOSPAWN: c_int = 1;
    const OPERATION_RUNNING: c_int = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CVolume {
        channels: u8,
        values: [u32; CHANNELS_MAX],
    }

    #[repr(C)]
    struct SampleSpec {
        format: c_int,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct ChannelMap {
        channels: u8,
        map: [c_int; CHANNELS_MAX],
    }

    /// pa_sink_info, as far as `mute` (what is read of it).
    #[repr(C)]
    struct SinkInfo {
        name: *const c_char,
        index: u32,
        description: *const c_char,
        sample_spec: SampleSpec,
        channel_map: ChannelMap,
        owner_module: u32,
        volume: CVolume,
        mute: c_int,
    }

    type Loop = *mut c_void;
    type Context = *mut c_void;
    type Op = *mut c_void;
    type SinkCb = unsafe extern "C" fn(Context, *const SinkInfo, c_int, *mut c_void);
    type DoneCb = unsafe extern "C" fn(Context, c_int, *mut c_void);

    struct Pulse {
        _lib: Library,
        mainloop_new: unsafe extern "C" fn() -> Loop,
        mainloop_get_api: unsafe extern "C" fn(Loop) -> *mut c_void,
        mainloop_iterate: unsafe extern "C" fn(Loop, c_int, *mut c_int) -> c_int,
        mainloop_free: unsafe extern "C" fn(Loop),
        context_new: unsafe extern "C" fn(*mut c_void, *const c_char) -> Context,
        context_connect: unsafe extern "C" fn(Context, *const c_char, c_int, *const c_void) -> c_int,
        context_get_state: unsafe extern "C" fn(Context) -> c_int,
        context_disconnect: unsafe extern "C" fn(Context),
        context_unref: unsafe extern "C" fn(Context),
        get_sink_info_by_name: unsafe extern "C" fn(Context, *const c_char, SinkCb, *mut c_void) -> Op,
        set_sink_volume_by_name: unsafe extern "C" fn(Context, *const c_char, *const CVolume, DoneCb, *mut c_void) -> Op,
        set_sink_mute_by_name: unsafe extern "C" fn(Context, *const c_char, c_int, DoneCb, *mut c_void) -> Op,
        operation_get_state: unsafe extern "C" fn(Op) -> c_int,
        operation_unref: unsafe extern "C" fn(Op),
        operation_cancel: unsafe extern "C" fn(Op),
        cvolume_max: unsafe extern "C" fn(*const CVolume) -> u32,
        cvolume_scale: unsafe extern "C" fn(*mut CVolume, u32) -> *mut CVolume,
        cvolume_valid: unsafe extern "C" fn(*const CVolume) -> c_int,
    }

    // SAFETY: the library's functions are thread-safe to call through; the connection is
    // used under CONN's lock only.
    unsafe impl Send for Pulse {}
    // SAFETY: as above.
    unsafe impl Sync for Pulse {}

    fn pulse() -> Option<&'static Pulse> {
        static P: OnceLock<Option<Pulse>> = OnceLock::new();
        P.get_or_init(|| {
            let lib = Library::open(&[c"libpulse.so.0"])?;
            macro_rules! f {
                ($n:literal) => {
                    // SAFETY: the symbol is libpulse's function of the field's type.
                    unsafe { core::mem::transmute::<*mut c_void, _>(lib.symbol($n)?) }
                };
            }
            Some(Pulse {
                mainloop_new: f!(c"pa_mainloop_new"),
                mainloop_get_api: f!(c"pa_mainloop_get_api"),
                mainloop_iterate: f!(c"pa_mainloop_iterate"),
                mainloop_free: f!(c"pa_mainloop_free"),
                context_new: f!(c"pa_context_new"),
                context_connect: f!(c"pa_context_connect"),
                context_get_state: f!(c"pa_context_get_state"),
                context_disconnect: f!(c"pa_context_disconnect"),
                context_unref: f!(c"pa_context_unref"),
                get_sink_info_by_name: f!(c"pa_context_get_sink_info_by_name"),
                set_sink_volume_by_name: f!(c"pa_context_set_sink_volume_by_name"),
                set_sink_mute_by_name: f!(c"pa_context_set_sink_mute_by_name"),
                operation_get_state: f!(c"pa_operation_get_state"),
                operation_unref: f!(c"pa_operation_unref"),
                operation_cancel: f!(c"pa_operation_cancel"),
                cvolume_max: f!(c"pa_cvolume_max"),
                cvolume_scale: f!(c"pa_cvolume_scale"),
                cvolume_valid: f!(c"pa_cvolume_valid"),
                _lib: lib,
            })
        })
        .as_ref()
    }

    struct Conn {
        lp: usize,
        ctx: usize,
    }

    static CONN: Mutex<Conn> = Mutex::new(Conn { lp: 0, ctx: 0 });
    const SINK: &core::ffi::CStr = c"@DEFAULT_SINK@";

    fn drop_conn(p: &Pulse, c: &mut Conn) {
        // SAFETY: what this module made, let go once.
        unsafe {
            if c.ctx != 0 {
                (p.context_disconnect)(c.ctx as Context);
                (p.context_unref)(c.ctx as Context);
            }
            if c.lp != 0 {
                (p.mainloop_free)(c.lp as Loop);
            }
        }
        c.ctx = 0;
        c.lp = 0;
    }

    /// Iterates the main loop until `done`, two seconds at most.
    fn run_until(p: &Pulse, c: &Conn, mut done: impl FnMut() -> bool) -> bool {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !done() {
            // SAFETY: the connection's own loop.
            let n = unsafe { (p.mainloop_iterate)(c.lp as Loop, 0, null_mut()) };
            if n < 0 {
                return false;
            }
            if done() {
                break;
            }
            if std::time::Instant::now() > until {
                return false;
            }
            if n == 0 {
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        }
        true
    }

    fn context(p: &Pulse, c: &mut Conn) -> bool {
        // SAFETY: a live context.
        if c.ctx != 0 && unsafe { (p.context_get_state)(c.ctx as Context) } == CONTEXT_READY {
            return true;
        }
        drop_conn(p, c);
        // SAFETY: libpulse's constructors; a failed one leaves null, which drop_conn skips.
        unsafe {
            c.lp = (p.mainloop_new)() as usize;
            if c.lp == 0 {
                return false;
            }
            c.ctx = (p.context_new)((p.mainloop_get_api)(c.lp as Loop), c"dil-volume".as_ptr()) as usize;
            if c.ctx == 0 || (p.context_connect)(c.ctx as Context, core::ptr::null(), CONTEXT_NOAUTOSPAWN, core::ptr::null()) < 0 {
                drop_conn(p, c);
                return false;
            }
        }
        let ctx = c.ctx;
        let up = run_until(p, c, || {
            // SAFETY: the context just made.
            let s = unsafe { (p.context_get_state)(ctx as Context) };
            s == CONTEXT_READY || s == CONTEXT_FAILED || s == CONTEXT_TERMINATED
        });
        // SAFETY: as above.
        if !up || unsafe { (p.context_get_state)(c.ctx as Context) } != CONTEXT_READY {
            drop_conn(p, c);
            return false;
        }
        true
    }

    fn wait(p: &Pulse, c: &Conn, op: Op) -> bool {
        if op.is_null() {
            return false;
        }
        // SAFETY: a live operation, unreferenced once.
        let ok = run_until(p, c, || unsafe { (p.operation_get_state)(op) } != OPERATION_RUNNING);
        unsafe {
            if !ok {
                (p.operation_cancel)(op);
            }
            (p.operation_unref)(op);
        }
        ok
    }

    #[derive(Default)]
    struct Sink {
        found: bool,
        volume: Option<CVolume>,
        mute: c_int,
    }

    unsafe extern "C" fn on_sink(_c: Context, i: *const SinkInfo, eol: c_int, user: *mut c_void) {
        if eol != 0 || i.is_null() {
            return;
        }
        // SAFETY: libpulse hands a live pa_sink_info and the Sink read_sink passed.
        unsafe {
            let s = &mut *(user as *mut Sink);
            s.found = true;
            s.volume = Some((*i).volume);
            s.mute = (*i).mute;
        }
    }

    unsafe extern "C" fn on_done(_c: Context, success: c_int, user: *mut c_void) {
        // SAFETY: the c_int the caller passed.
        unsafe { *(user as *mut c_int) = success };
    }

    fn read_sink(p: &Pulse, c: &mut Conn) -> Option<Sink> {
        if !context(p, c) {
            return None;
        }
        let mut s = Sink::default();
        // SAFETY: the callback writes into `s`, which outlives the wait.
        let op = unsafe { (p.get_sink_info_by_name)(c.ctx as Context, SINK.as_ptr(), on_sink, &mut s as *mut Sink as *mut c_void) };
        if !wait(p, c, op) {
            drop_conn(p, c);
            return None;
        }
        s.found.then_some(s)
    }

    pub fn available() -> bool {
        let Some(p) = pulse() else { return false };
        read_sink(p, &mut CONN.lock().unwrap_or_else(|e| e.into_inner())).is_some()
    }

    pub fn level() -> Option<i32> {
        let p = pulse()?;
        let s = read_sink(p, &mut CONN.lock().unwrap_or_else(|e| e.into_inner()))?;
        let v = s.volume?;
        // SAFETY: a pa_cvolume read from the sink.
        if unsafe { (p.cvolume_valid)(&v) } == 0 {
            return None;
        }
        // SAFETY: as above.
        let m = unsafe { (p.cvolume_max)(&v) };
        Some((f64::from(m) * 100.0 / f64::from(VOLUME_NORM) + 0.5) as i32)
    }

    pub fn set_level(percent: i32) -> bool {
        let Some(p) = pulse() else { return false };
        let mut c = CONN.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = read_sink(p, &mut c) else { return false };
        let Some(mut v) = s.volume else { return false };
        // SAFETY: a pa_cvolume read from the sink, scaled in place.
        if unsafe { (p.cvolume_valid)(&v) } == 0 {
            return false;
        }
        let target = (f64::from(percent) * f64::from(VOLUME_NORM) / 100.0 + 0.5) as u32;
        let mut done: c_int = 0;
        // SAFETY: the volume and `done` outlive the wait.
        let op = unsafe {
            (p.cvolume_scale)(&mut v, target);
            (p.set_sink_volume_by_name)(c.ctx as Context, SINK.as_ptr(), &v, on_done, &mut done as *mut c_int as *mut c_void)
        };
        if !wait(p, &c, op) {
            drop_conn(p, &mut c);
            return false;
        }
        done != 0
    }

    pub fn muted() -> Option<bool> {
        let p = pulse()?;
        let s = read_sink(p, &mut CONN.lock().unwrap_or_else(|e| e.into_inner()))?;
        Some(s.mute != 0)
    }

    pub fn set_muted(m: bool) -> bool {
        let Some(p) = pulse() else { return false };
        let mut c = CONN.lock().unwrap_or_else(|e| e.into_inner());
        if !context(p, &mut c) {
            return false;
        }
        let mut done: c_int = 0;
        // SAFETY: `done` outlives the wait.
        let op = unsafe { (p.set_sink_mute_by_name)(c.ctx as Context, SINK.as_ptr(), c_int::from(m), on_done, &mut done as *mut c_int as *mut c_void) };
        if !wait(p, &c, op) {
            drop_conn(p, &mut c);
            return false;
        }
        done != 0
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use core::ffi::c_void;

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectHasProperty(id: u32, a: *const Address) -> u8;
        fn AudioObjectGetPropertyData(id: u32, a: *const Address, ql: u32, q: *const c_void, n: *mut u32, out: *mut c_void) -> i32;
        fn AudioObjectSetPropertyData(id: u32, a: *const Address, ql: u32, q: *const c_void, n: u32, v: *const c_void) -> i32;
        fn AudioObjectIsPropertySettable(id: u32, a: *const Address, settable: *mut u8) -> i32;
    }

    const fn fourcc(s: &[u8; 4]) -> u32 {
        (s[0] as u32) << 24 | (s[1] as u32) << 16 | (s[2] as u32) << 8 | s[3] as u32
    }
    const VOLUME_SCALAR: u32 = fourcc(b"volm");
    const MUTE: u32 = fourcc(b"mute");
    const SCOPE_OUTPUT: u32 = fourcc(b"outp");
    const SCOPE_GLOBAL: u32 = fourcc(b"glob");
    const DEFAULT_OUTPUT: u32 = fourcc(b"dOut");
    const MAIN: u32 = 0;
    const SYSTEM_OBJECT: u32 = 1;
    const UNKNOWN: u32 = 0;

    fn addr(sel: u32, el: u32) -> Address {
        Address { selector: sel, scope: SCOPE_OUTPUT, element: el }
    }

    fn has(d: u32, sel: u32, el: u32) -> bool {
        // SAFETY: a plain query.
        unsafe { AudioObjectHasProperty(d, &addr(sel, el)) != 0 }
    }

    fn read<T: Default>(d: u32, sel: u32, el: u32) -> Option<T> {
        let mut v = T::default();
        let mut n = core::mem::size_of::<T>() as u32;
        // SAFETY: a buffer of the size said.
        (unsafe { AudioObjectGetPropertyData(d, &addr(sel, el), 0, core::ptr::null(), &mut n, &mut v as *mut T as *mut c_void) } == 0).then_some(v)
    }

    fn write<T>(d: u32, sel: u32, el: u32, v: T) -> bool {
        let a = addr(sel, el);
        let mut settable = 0u8;
        // SAFETY: plain calls with values of the size said.
        unsafe { AudioObjectIsPropertySettable(d, &a, &mut settable) == 0 && settable != 0 && AudioObjectSetPropertyData(d, &a, 0, core::ptr::null(), core::mem::size_of::<T>() as u32, &v as *const T as *const c_void) == 0 }
    }

    fn default_output() -> u32 {
        let a = Address { selector: DEFAULT_OUTPUT, scope: SCOPE_GLOBAL, element: MAIN };
        let mut d = UNKNOWN;
        let mut n = 4u32;
        // SAFETY: an AudioObjectID (u32) to write.
        if unsafe { AudioObjectGetPropertyData(SYSTEM_OBJECT, &a, 0, core::ptr::null(), &mut n, &mut d as *mut u32 as *mut c_void) } != 0 {
            return UNKNOWN;
        }
        d
    }

    pub fn available() -> bool {
        default_output() != UNKNOWN
    }

    pub fn level() -> Option<i32> {
        let d = default_output();
        if d == UNKNOWN {
            return None;
        }
        let v: f32 = if has(d, VOLUME_SCALAR, MAIN) {
            read(d, VOLUME_SCALAR, MAIN)?
        } else {
            [1, 2].iter().filter(|&&c| has(d, VOLUME_SCALAR, c)).filter_map(|&c| read::<f32>(d, VOLUME_SCALAR, c)).reduce(f32::max)?
        };
        Some((v * 100.0 + 0.5) as i32)
    }

    pub fn set_level(percent: i32) -> bool {
        let d = default_output();
        if d == UNKNOWN {
            return false;
        }
        let v = percent as f32 / 100.0;
        if has(d, VOLUME_SCALAR, MAIN) {
            return write(d, VOLUME_SCALAR, MAIN, v);
        }
        let mut any = false;
        for c in [1, 2] {
            if has(d, VOLUME_SCALAR, c) {
                any = write(d, VOLUME_SCALAR, c, v) || any;
            }
        }
        any
    }

    pub fn muted() -> Option<bool> {
        let d = default_output();
        if d == UNKNOWN || !has(d, MUTE, MAIN) {
            return None;
        }
        read::<u32>(d, MUTE, MAIN).map(|m| m != 0)
    }

    pub fn set_muted(m: bool) -> bool {
        let d = default_output();
        d != UNKNOWN && has(d, MUTE, MAIN) && write(d, MUTE, MAIN, u32::from(m))
    }
}

#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", not(target_os = "android")))))]
mod imp {
    pub fn available() -> bool {
        false
    }
    pub fn level() -> Option<i32> {
        None
    }
    pub fn set_level(_percent: i32) -> bool {
        false
    }
    pub fn muted() -> Option<bool> {
        None
    }
    pub fn set_muted(_m: bool) -> bool {
        false
    }
}
