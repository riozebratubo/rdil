//! WASAPI shared-mode streams (DIL's dil_audio_win32.cpp), for rdil-audio: a thread per
//! stream, event-driven, in MMCSS's "Pro Audio" class; 32-bit float at the device's own
//! channel count; IAudioClient3's smallest period when low latency is asked for and the
//! format allows; a lost or changed default device followed by setting the stream up
//! again (DIL hears the change from an IMMNotificationClient; here the 2-second wake the
//! loop has anyway compares the default device's id).

use crate::com::{Com, Guid, Hresult, Obj, slot};
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(sa: *mut c_void, manual: i32, initial: i32, name: *const u16) -> *mut c_void;
    fn SetEvent(h: *mut c_void) -> i32;
    fn CloseHandle(h: *mut c_void) -> i32;
    fn WaitForMultipleObjects(n: u32, h: *const *mut c_void, all: i32, ms: u32) -> u32;
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(m: *mut c_void, name: *const core::ffi::c_char) -> *mut c_void;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> Hresult;
    fn CoUninitialize();
    fn CoTaskMemFree(p: *mut c_void);
}

const CLSID_ENUMERATOR: Guid = Guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
const IID_ENUMERATOR: Guid = Guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);
const IID_AUDIO_CLIENT: Guid = Guid(0x1CB9AD4C, 0xDBFA, 0x4c32, [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2]);
const IID_AUDIO_CLIENT3: Guid = Guid(0x7ED4EE07, 0x8E67, 0x4CD4, [0x8C, 0x1A, 0x2B, 0x7A, 0x59, 0x87, 0xAD, 0x42]);
const IID_RENDER: Guid = Guid(0xF294ACFC, 0x3146, 0x4483, [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2]);
const IID_CAPTURE: Guid = Guid(0xC8ADBD64, 0xE71E, 0x48a0, [0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17]);
const SUBTYPE_FLOAT: Guid = Guid(0x00000003, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
const CLSCTX_ALL: u32 = 0x17;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const STREAMFLAGS_EVENTCALLBACK: u32 = 0x0004_0000;
const STREAMFLAGS_NOPERSIST: u32 = 0x0008_0000;
const STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;
const STREAMFLAGS_SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
const E_DEVICE_INVALIDATED: Hresult = 0x8889_0004_u32 as i32;
const BUFFERFLAGS_DATA_DISCONTINUITY: u32 = 0x1;
const BUFFERFLAGS_SILENT: u32 = 0x2;

#[repr(C, packed(1))]
#[derive(Clone, Copy, Default)]
struct WaveFormatEx {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_per_sec: u32,
    block_align: u16,
    bits: u16,
    cb_size: u16,
}

#[repr(C, packed(1))]
#[derive(Clone, Copy, Default)]
struct WaveFormatExtensible {
    format: WaveFormatEx,
    valid_bits: u16,
    channel_mask: u32,
    sub_format: Guid,
}

pub use crate::audio_io::{Callbacks, Granted, Latency};

struct Ctl {
    /// the stream's own wake (start, stop, quit)
    ctl: usize,
    quit: AtomicBool,
    want_running: AtomicBool,
    glitches: AtomicU64,
    granted: Mutex<Granted>,
    /// (reported, ok, error)
    ready: Mutex<(bool, bool, String)>,
    ready_cv: Condvar,
}

/// One open stream; closed (its thread ended) when it goes.
pub struct Device {
    ctl: Arc<Ctl>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Device {
    /// Opens the default output (or, `capture`, input) device: started. Err says why not.
    pub fn open(capture: bool, rate: i32, latency: Latency, cb: Callbacks) -> Result<Device, String> {
        // SAFETY: an auto-reset event, closed by Drop.
        let ctl_ev = unsafe { CreateEventW(null_mut(), 0, 0, null()) };
        let ctl = Arc::new(Ctl { ctl: ctl_ev as usize, quit: AtomicBool::new(false), want_running: AtomicBool::new(true), glitches: AtomicU64::new(0), granted: Mutex::new(Granted::default()), ready: Mutex::new((false, false, String::new())), ready_cv: Condvar::new() });
        let c2 = ctl.clone();
        let thread = std::thread::Builder::new().name(if capture { "rdil-audio-in".into() } else { "rdil-audio-out".into() }).spawn(move || run(capture, rate, latency, cb, &c2)).map_err(|e| e.to_string())?;
        let mut g = ctl.ready.lock().unwrap_or_else(|e| e.into_inner());
        while !g.0 {
            g = ctl.ready_cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        let (ok, err) = (g.1, g.2.clone());
        drop(g);
        let dev = Device { ctl, thread: Some(thread) };
        if ok { Ok(dev) } else { Err(err) }
    }

    pub fn granted(&self) -> Granted {
        *self.ctl.granted.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wake(&self) {
        // SAFETY: the stream's own event, alive while the Device is.
        unsafe { SetEvent(self.ctl.ctl as *mut c_void) };
    }

    pub fn start(&self) {
        self.ctl.want_running.store(true, Ordering::Release);
        self.wake();
    }

    pub fn stop(&self) {
        self.ctl.want_running.store(false, Ordering::Release);
        self.wake();
    }

    /// Underruns on output, discontinuities on input.
    pub fn glitches(&self) -> u64 {
        self.ctl.glitches.load(Ordering::Relaxed)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.ctl.quit.store(true, Ordering::Release);
        self.wake();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        // SAFETY: the event made in open, no one waits on it now.
        unsafe { CloseHandle(self.ctl.ctl as *mut c_void) };
    }
}

fn report(ctl: &Ctl, ok: bool, err: &str) {
    let mut g = ctl.ready.lock().unwrap_or_else(|e| e.into_inner());
    if g.0 {
        return;
    }
    *g = (true, ok, err.to_string());
    ctl.ready_cv.notify_all();
}

fn hr_text(what: &str, hr: Hresult) -> String {
    format!("{what} failed (0x{:08x})", hr as u32)
}

/// MMCSS's "Pro Audio" for this thread (avrt.dll, loaded as needed): the handle to leave.
fn mmcss_join() -> usize {
    let name: Vec<u16> = "avrt.dll\0".encode_utf16().collect();
    let task: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
    // SAFETY: the function's documented signature; a null module or symbol is checked.
    unsafe {
        let m = LoadLibraryW(name.as_ptr());
        if m.is_null() {
            return 0;
        }
        let f = GetProcAddress(m, c"AvSetMmThreadCharacteristicsW".as_ptr());
        if f.is_null() {
            return 0;
        }
        let f: unsafe extern "system" fn(*const u16, *mut u32) -> *mut c_void = core::mem::transmute(f);
        let mut idx = 0u32;
        f(task.as_ptr(), &mut idx) as usize
    }
}

fn mmcss_leave(h: usize) {
    if h == 0 {
        return;
    }
    let name: Vec<u16> = "avrt.dll\0".encode_utf16().collect();
    // SAFETY: as mmcss_join (the library is loaded: join loaded it).
    unsafe {
        let m = LoadLibraryW(name.as_ptr());
        let f = if m.is_null() { null_mut() } else { GetProcAddress(m, c"AvRevertMmThreadCharacteristics".as_ptr()) };
        if !f.is_null() {
            let f: unsafe extern "system" fn(*mut c_void) -> i32 = core::mem::transmute(f);
            f(h as *mut c_void);
        }
    }
}

/// The stream as set up on its thread.
struct Live {
    client: Com,
    render: Option<Com>,
    capture: Option<Com>,
    frames: u32,
    ch: usize,
    running: bool,
    zeros: Vec<f32>,
    device_id: String,
}

fn default_device(en: &Com, capture: bool) -> Option<(Com, String)> {
    let mut d = null_mut();
    // SAFETY: IMMDeviceEnumerator::GetDefaultAudioEndpoint (slot 4): eRender 0 / eCapture 1,
    // eConsole 0.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, i32, i32, *mut Obj) -> Hresult>(en.0, 4)(en.0, i32::from(capture), 0, &mut d) };
    let dev = Com::made(hr, d).ok()?;
    let mut id: *mut u16 = null_mut();
    // SAFETY: IMMDevice::GetId (slot 5), freed with CoTaskMemFree.
    let id = unsafe {
        if slot::<unsafe extern "system" fn(Obj, *mut *mut u16) -> Hresult>(dev.0, 5)(dev.0, &mut id) >= 0 && !id.is_null() {
            crate::com::take_co_string(id)
        } else {
            String::new()
        }
    };
    Some((dev, id))
}

fn setup(en: &Com, capture: bool, want_rate: i32, latency: Latency, evt: *mut c_void) -> Result<(Live, Granted), String> {
    let (dev, device_id) = default_device(en, capture).ok_or_else(|| if capture { "no microphone".to_string() } else { "no audio output device".to_string() })?;
    let mut c = null_mut();
    // SAFETY: IMMDevice::Activate (slot 3).
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, u32, *const c_void, *mut Obj) -> Hresult>(dev.0, 3)(dev.0, &IID_AUDIO_CLIENT, CLSCTX_ALL, null(), &mut c) };
    let client = Com::made(hr, c).map_err(|hr| hr_text("IMMDevice::Activate", hr))?;
    let mut mix: *mut WaveFormatEx = null_mut();
    // SAFETY: IAudioClient::GetMixFormat (slot 8): a CoTaskMem block, freed below.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut *mut WaveFormatEx) -> Hresult>(client.0, 8)(client.0, &mut mix) };
    if hr < 0 || mix.is_null() {
        return Err(hr_text("GetMixFormat", hr));
    }
    // SAFETY: the mix format the call wrote; an extensible one is read as such.
    let (mix_rate, mix_ch, mix_float, mask, ext) = unsafe {
        let m = mix.read_unaligned();
        let ext = m.tag == WAVE_FORMAT_EXTENSIBLE;
        let (float, mask) = if ext {
            let x = (mix as *const WaveFormatExtensible).read_unaligned();
            let (sub, mask) = (x.sub_format, x.channel_mask);
            (sub == SUBTYPE_FLOAT, mask)
        } else {
            (m.tag == WAVE_FORMAT_IEEE_FLOAT, 0)
        };
        (m.rate as i32, m.channels as usize, float && m.bits == 32, mask, ext)
    };
    let rate = if want_rate > 0 { want_rate } else { mix_rate };
    let ch = mix_ch;
    let fmt = WaveFormatExtensible {
        format: WaveFormatEx { tag: WAVE_FORMAT_EXTENSIBLE, channels: ch as u16, rate: rate as u32, bytes_per_sec: (rate as u32) * 4 * ch as u32, block_align: (4 * ch) as u16, bits: 32, cb_size: 22 },
        valid_bits: 32,
        channel_mask: if ext { mask } else if ch == 1 { 0x4 } else { 0x3 },
        sub_format: SUBTYPE_FLOAT,
    };
    let mut done = false;
    let mut period = 0u32;
    if latency == Latency::Low
        && rate == mix_rate
        && mix_float
        && let Some(c3) = query(&client, &IID_AUDIO_CLIENT3)
    {
        let (mut def, mut fund, mut mn, mut mx) = (0u32, 0u32, 0u32, 0u32);
        // SAFETY: IAudioClient3::GetSharedModeEnginePeriod (18) and
        // InitializeSharedAudioStream (20), with the mix format the device gave.
        let h1 = unsafe { slot::<unsafe extern "system" fn(Obj, *const WaveFormatEx, *mut u32, *mut u32, *mut u32, *mut u32) -> Hresult>(c3.0, 18)(c3.0, mix, &mut def, &mut fund, &mut mn, &mut mx) };
        // SAFETY: as above (slot 20).
        let h2 = if h1 >= 0 { unsafe { slot::<unsafe extern "system" fn(Obj, u32, u32, *const WaveFormatEx, *const Guid) -> Hresult>(c3.0, 20)(c3.0, STREAMFLAGS_EVENTCALLBACK, mn, mix, null()) } } else { h1 };
        if std::env::var_os("DIL_AUDIO_DEBUG").is_some() {
            eprintln!("rdil.audio: IAudioClient3 periods def {def} fund {fund} min {mn} max {mx}: 0x{:08x} 0x{:08x}", h1 as u32, h2 as u32);
        }
        if h2 >= 0 {
            done = true;
            period = mn;
        }
    }
    // SAFETY: the block GetMixFormat allocated.
    unsafe { CoTaskMemFree(mix as *mut c_void) };
    if !done {
        // 100 ns units: the engine's minimum, 20 ms, 100 ms
        let dur: i64 = match latency {
            Latency::Low => 0,
            Latency::Normal => 200_000,
            Latency::PowerSaving => 1_000_000,
        };
        let mut flags = STREAMFLAGS_EVENTCALLBACK | STREAMFLAGS_NOPERSIST;
        if rate != mix_rate || !mix_float {
            flags |= STREAMFLAGS_AUTOCONVERTPCM | STREAMFLAGS_SRC_DEFAULT_QUALITY;
        }
        // SAFETY: IAudioClient::Initialize (slot 3), shared mode 0, the format above.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, i32, u32, i64, i64, *const WaveFormatExtensible, *const Guid) -> Hresult>(client.0, 3)(client.0, 0, flags, dur, 0, &fmt, null()) };
        if hr < 0 {
            return Err(hr_text("IAudioClient::Initialize", hr));
        }
    }
    // SAFETY: SetEventHandle (13), GetBufferSize (4), GetService (14), GetStreamLatency (5),
    // GetDevicePeriod (9) on the client just initialised.
    unsafe {
        let hr = slot::<unsafe extern "system" fn(Obj, *mut c_void) -> Hresult>(client.0, 13)(client.0, evt);
        if hr < 0 {
            return Err(hr_text("SetEventHandle", hr));
        }
        let mut frames = 0u32;
        slot::<unsafe extern "system" fn(Obj, *mut u32) -> Hresult>(client.0, 4)(client.0, &mut frames);
        let mut svc = null_mut();
        let hr = slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(client.0, 14)(client.0, if capture { &IID_CAPTURE } else { &IID_RENDER }, &mut svc);
        let svc = Com::made(hr, svc).map_err(|hr| hr_text("GetService", hr))?;
        let mut lat = 0i64;
        slot::<unsafe extern "system" fn(Obj, *mut i64) -> Hresult>(client.0, 5)(client.0, &mut lat);
        if period == 0 {
            let (mut def, mut mn) = (0i64, 0i64);
            if slot::<unsafe extern "system" fn(Obj, *mut i64, *mut i64) -> Hresult>(client.0, 9)(client.0, &mut def, &mut mn) >= 0 && def > 0 {
                period = ((def * i64::from(rate) + 5_000_000) / 10_000_000) as u32;
            }
        }
        let g = Granted {
            sample_rate: rate,
            channels: ch as i32,
            buffer_frames: if period > 0 && period < frames { period as i32 } else { frames as i32 },
            latency_ms: lat as f64 / 10_000.0 + if capture { 0.0 } else { 1000.0 * f64::from(frames) / f64::from(rate) },
        };
        let (render, capture_c) = if capture { (None, Some(svc)) } else { (Some(svc), None) };
        Ok((Live { client, render, capture: capture_c, frames, ch, running: false, zeros: vec![0.0; frames as usize * ch + 64], device_id }, g))
    }
}

fn query(c: &Com, iid: &Guid) -> Option<Com> {
    let mut out = null_mut();
    // SAFETY: IUnknown::QueryInterface.
    let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(c.0, 0)(c.0, iid, &mut out) };
    Com::made(hr, out).ok()
}

impl Live {
    fn prefill(&mut self, cb: &mut Callbacks) {
        let (Some(r), Some(f)) = (&self.render, cb.render.as_mut()) else { return };
        let mut pad = 0u32;
        // SAFETY: GetCurrentPadding (6); IAudioRenderClient::GetBuffer (3) / ReleaseBuffer (4)
        // over the frames free, which the call hands as a float buffer of that many frames.
        unsafe {
            if slot::<unsafe extern "system" fn(Obj, *mut u32) -> Hresult>(self.client.0, 6)(self.client.0, &mut pad) < 0 || pad >= self.frames {
                return;
            }
            let n = self.frames - pad;
            let mut data: *mut u8 = null_mut();
            if slot::<unsafe extern "system" fn(Obj, u32, *mut *mut u8) -> Hresult>(r.0, 3)(r.0, n, &mut data) >= 0 {
                f(core::slice::from_raw_parts_mut(data as *mut f32, n as usize * self.ch), n as usize, self.ch);
                slot::<unsafe extern "system" fn(Obj, u32, u32) -> Hresult>(r.0, 4)(r.0, n, 0);
            }
        }
    }

    fn set_running(&mut self, on: bool, cb: &mut Callbacks) {
        if on == self.running {
            return;
        }
        if on {
            self.prefill(cb);
        }
        // SAFETY: IAudioClient::Start (10) / Stop (11).
        unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(self.client.0, if on { 10 } else { 11 })(self.client.0) };
        self.running = on;
    }

    /// One wake's worth: false when the device has gone.
    fn pump(&mut self, cb: &mut Callbacks, glitches: &AtomicU64) -> bool {
        if let Some(c) = &self.capture {
            loop {
                let mut n = 0u32;
                // SAFETY: IAudioCaptureClient::GetNextPacketSize (5), GetBuffer (3),
                // ReleaseBuffer (4): the packet is `got` frames of floats while held.
                unsafe {
                    let hr = slot::<unsafe extern "system" fn(Obj, *mut u32) -> Hresult>(c.0, 5)(c.0, &mut n);
                    if hr == E_DEVICE_INVALIDATED {
                        return false;
                    }
                    if hr < 0 || n == 0 {
                        return true;
                    }
                    let (mut data, mut got, mut flags): (*mut u8, u32, u32) = (null_mut(), 0, 0);
                    let hr = slot::<unsafe extern "system" fn(Obj, *mut *mut u8, *mut u32, *mut u32, *mut u64, *mut u64) -> Hresult>(c.0, 3)(c.0, &mut data, &mut got, &mut flags, null_mut(), null_mut());
                    if hr == E_DEVICE_INVALIDATED {
                        return false;
                    }
                    if hr < 0 {
                        return true;
                    }
                    if flags & BUFFERFLAGS_DATA_DISCONTINUITY != 0 {
                        glitches.fetch_add(1, Ordering::Relaxed);
                    }
                    let len = got as usize * self.ch;
                    if got > 0
                        && let Some(f) = cb.capture.as_mut()
                    {
                        if flags & BUFFERFLAGS_SILENT != 0 && len <= self.zeros.len() {
                            f(&self.zeros[..len], got as usize, self.ch);
                        } else {
                            f(core::slice::from_raw_parts(data as *const f32, len), got as usize, self.ch);
                        }
                    }
                    slot::<unsafe extern "system" fn(Obj, u32) -> Hresult>(c.0, 4)(c.0, got);
                }
            }
        }
        let Some(r) = &self.render else { return true };
        let mut pad = 0u32;
        // SAFETY: as prefill.
        unsafe {
            let hr = slot::<unsafe extern "system" fn(Obj, *mut u32) -> Hresult>(self.client.0, 6)(self.client.0, &mut pad);
            if hr == E_DEVICE_INVALIDATED {
                return false;
            }
            if hr < 0 {
                return true;
            }
            if pad == 0 {
                // the engine had drained it: it played silence
                glitches.fetch_add(1, Ordering::Relaxed);
            }
            let avail = self.frames - pad;
            if avail == 0 {
                return true;
            }
            let mut data: *mut u8 = null_mut();
            let hr = slot::<unsafe extern "system" fn(Obj, u32, *mut *mut u8) -> Hresult>(r.0, 3)(r.0, avail, &mut data);
            if hr == E_DEVICE_INVALIDATED {
                return false;
            }
            if hr < 0 {
                return true;
            }
            if let Some(f) = cb.render.as_mut() {
                f(core::slice::from_raw_parts_mut(data as *mut f32, avail as usize * self.ch), avail as usize, self.ch);
            }
            slot::<unsafe extern "system" fn(Obj, u32, u32) -> Hresult>(r.0, 4)(r.0, avail, 0);
        }
        true
    }

    fn teardown(&mut self, cb: &mut Callbacks) {
        self.set_running(false, cb);
    }
}

fn run(capture: bool, rate: i32, latency: Latency, mut cb: Callbacks, ctl: &Ctl) {
    // SAFETY: the thread's own apartment, left at the end.
    let co = unsafe { CoInitializeEx(null_mut(), 0) };
    let mm = mmcss_join();
    // SAFETY: an auto-reset event the client signals, closed at the end.
    let evt = unsafe { CreateEventW(null_mut(), 0, 0, null()) };
    let en = Com::create(&CLSID_ENUMERATOR, &IID_ENUMERATOR, false);
    let mut live = match &en {
        Err(_) => {
            report(ctl, false, "no audio service (MMDeviceEnumerator)");
            None
        }
        Ok(en) => match setup(en, capture, rate, latency, evt) {
            Ok((l, g)) => {
                *ctl.granted.lock().unwrap_or_else(|e| e.into_inner()) = g;
                report(ctl, true, "");
                Some(l)
            }
            Err(e) => {
                report(ctl, false, &e);
                None
            }
        },
    };
    if let (Ok(en), true) = (&en, live.is_some()) {
        if let Some(l) = live.as_mut() {
            l.set_running(ctl.want_running.load(Ordering::Acquire), &mut cb);
        }
        let waits = [evt, ctl.ctl as *mut c_void];
        while !ctl.quit.load(Ordering::Acquire) {
            // SAFETY: two live events.
            let r = unsafe { WaitForMultipleObjects(2, waits.as_ptr(), 0, 2000) };
            if ctl.quit.load(Ordering::Acquire) {
                break;
            }
            let mut lost = false;
            match r {
                // the stream's own wake, or two quiet seconds: start/stop, and the default
                // device asked for again (it moves when the person picks another)
                1 | 0x102 => {
                    let now = default_device(en, capture).map(|d| d.1);
                    if live.as_ref().is_some_and(|l| now.as_deref() != Some(l.device_id.as_str())) {
                        lost = true;
                    } else if let Some(l) = live.as_mut() {
                        l.set_running(ctl.want_running.load(Ordering::Acquire), &mut cb);
                    }
                }
                0 => {
                    if let Some(l) = live.as_mut()
                        && l.running
                    {
                        lost = !l.pump(&mut cb, &ctl.glitches);
                    }
                }
                _ => {}
            }
            if lost || live.is_none() {
                if let Some(mut l) = live.take() {
                    l.teardown(&mut cb);
                }
                match setup(en, capture, rate, latency, evt) {
                    Ok((mut l, g)) => {
                        *ctl.granted.lock().unwrap_or_else(|e| e.into_inner()) = g;
                        if let Some(m) = cb.moved.as_mut() {
                            m(g);
                        }
                        l.set_running(ctl.want_running.load(Ordering::Acquire), &mut cb);
                        live = Some(l);
                    }
                    Err(_) => {
                        // SAFETY: the stream's own wake, half a second at most.
                        unsafe { WaitForMultipleObjects(1, &waits[1], 0, 500) };
                    }
                }
            }
        }
    }
    if let Some(mut l) = live.take() {
        l.teardown(&mut cb);
    }
    drop(en);
    // SAFETY: the event made above; the apartment this thread joined.
    unsafe {
        CloseHandle(evt);
        mmcss_leave(mm);
        if co >= 0 {
            CoUninitialize();
        }
    }
}
