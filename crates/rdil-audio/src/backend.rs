//! What each platform's backend gives (DIL's dil_audio_backend.h): a device opened with
//! the stream's callbacks, its numbers, start/stop, its glitch count, and focus.

use crate::{CaptureFn, Granted, StreamOptions, Usage};

pub(crate) type Moved = Box<dyn FnMut(Granted) + Send>;

pub(crate) trait Device: Send {
    /// The device's own numbers: rate, its channel count, the buffer.
    fn granted(&self) -> Granted;
    fn start(&self);
    fn stop(&self);
    /// Underruns on output, overruns on input, as the platform counts them.
    fn glitches(&self) -> u64;
}

#[cfg(windows)]
mod imp {
    use super::{Device, Moved};
    use crate::{CaptureFn, Granted, Latency, RenderFn, StreamOptions};
    use rdil_sys::wasapi as w;

    struct Wasapi(w::Device);

    impl Device for Wasapi {
        fn granted(&self) -> Granted {
            let g = self.0.granted();
            Granted { sample_rate: g.sample_rate, channels: g.channels, buffer_frames: g.buffer_frames, latency_ms: g.latency_ms }
        }
        fn start(&self) {
            self.0.start();
        }
        fn stop(&self) {
            self.0.stop();
        }
        fn glitches(&self) -> u64 {
            self.0.glitches()
        }
    }

    fn latency(l: Latency) -> w::Latency {
        match l {
            Latency::Normal => w::Latency::Normal,
            Latency::Low => w::Latency::Low,
            Latency::PowerSaving => w::Latency::PowerSaving,
        }
    }

    fn moved(mut m: Moved) -> Box<dyn FnMut(w::Granted) + Send> {
        Box::new(move |g| m(Granted { sample_rate: g.sample_rate, channels: g.channels, buffer_frames: g.buffer_frames, latency_ms: g.latency_ms }))
    }

    pub fn open_output(want: &StreamOptions, render: RenderFn, m: Moved) -> Result<Box<dyn Device>, String> {
        let cb = w::Callbacks { render: Some(render), capture: None, moved: Some(moved(m)) };
        Ok(Box::new(Wasapi(w::Device::open(false, want.sample_rate, latency(want.latency), cb)?)))
    }

    pub fn open_input(want: &StreamOptions, capture: CaptureFn, m: Moved) -> Result<Box<dyn Device>, String> {
        let cb = w::Callbacks { render: None, capture: Some(capture), moved: Some(moved(m)) };
        Ok(Box::new(Wasapi(w::Device::open(true, want.sample_rate, latency(want.latency), cb)?)))
    }

    pub fn available() -> bool {
        true
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::{Device, Moved};
    use crate::{CaptureFn, Granted, Latency, RenderFn, StreamOptions, Usage};
    use rdil_sys::android::aaudio as aa;
    use rdil_sys::audio_io as io;

    struct AAudio(aa::Device);

    impl Device for AAudio {
        fn granted(&self) -> Granted {
            let g = self.0.granted();
            Granted { sample_rate: g.sample_rate, channels: g.channels, buffer_frames: g.buffer_frames, latency_ms: g.latency_ms }
        }
        fn start(&self) {
            self.0.start();
        }
        fn stop(&self) {
            self.0.stop();
        }
        fn glitches(&self) -> u64 {
            self.0.glitches()
        }
    }

    fn latency(l: Latency) -> io::Latency {
        match l {
            Latency::Normal => io::Latency::Normal,
            Latency::Low => io::Latency::Low,
            Latency::PowerSaving => io::Latency::PowerSaving,
        }
    }

    fn moved(mut m: Moved) -> Box<dyn FnMut(io::Granted) + Send> {
        Box::new(move |g| m(Granted { sample_rate: g.sample_rate, channels: g.channels, buffer_frames: g.buffer_frames, latency_ms: g.latency_ms }))
    }

    #[cfg(feature = "opensl")]
    struct OpenSl(rdil_sys::android::opensl::Device);

    #[cfg(feature = "opensl")]
    impl Device for OpenSl {
        fn granted(&self) -> Granted {
            let g = self.0.granted();
            Granted { sample_rate: g.sample_rate, channels: g.channels, buffer_frames: g.buffer_frames, latency_ms: g.latency_ms }
        }
        fn start(&self) {
            self.0.start();
        }
        fn stop(&self) {
            self.0.stop();
        }
        fn glitches(&self) -> u64 {
            self.0.glitches()
        }
    }

    /// AAudio where the phone has it; behind it OpenSL ES, with the `opensl` feature.
    fn open(input: bool, want: &StreamOptions, cb: io::Callbacks) -> Result<Box<dyn Device>, String> {
        if aa::available() {
            return Ok(Box::new(AAudio(aa::Device::open(input, want.sample_rate, want.channels, latency(want.latency), !input && want.usage == Usage::Alarm, cb)?)));
        }
        #[cfg(feature = "opensl")]
        return Ok(Box::new(OpenSl(rdil_sys::android::opensl::Device::open(input, want.sample_rate, want.channels, latency(want.latency), cb)?)));
        #[cfg(not(feature = "opensl"))]
        Err("no AAudio on this device (Android 8.0 and later); the audio_opensl feature adds OpenSL ES for Android 7".into())
    }

    pub fn open_output(want: &StreamOptions, render: RenderFn, m: Moved) -> Result<Box<dyn Device>, String> {
        open(false, want, io::Callbacks { render: Some(render), capture: None, moved: Some(moved(m)) })
    }

    pub fn open_input(want: &StreamOptions, capture: CaptureFn, m: Moved) -> Result<Box<dyn Device>, String> {
        open(true, want, io::Callbacks { render: None, capture: Some(capture), moved: Some(moved(m)) })
    }

    pub fn available() -> bool {
        cfg!(feature = "opensl") || aa::available()
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{Device, Moved};
    use crate::{CaptureFn, Granted, Latency, RenderFn, StreamOptions};
    use rdil_sys::audio_io as io;
    use rdil_sys::macos::coreaudio as ca;

    struct CoreAudio(ca::Device);

    impl Device for CoreAudio {
        fn granted(&self) -> Granted {
            let g = self.0.granted();
            Granted { sample_rate: g.sample_rate, channels: g.channels, buffer_frames: g.buffer_frames, latency_ms: g.latency_ms }
        }
        fn start(&self) {
            self.0.start();
        }
        fn stop(&self) {
            self.0.stop();
        }
        fn glitches(&self) -> u64 {
            self.0.glitches()
        }
    }

    fn latency(l: Latency) -> io::Latency {
        match l {
            Latency::Normal => io::Latency::Normal,
            Latency::Low => io::Latency::Low,
            Latency::PowerSaving => io::Latency::PowerSaving,
        }
    }

    // The default output unit follows a device change by itself (DIL's): `moved` is never heard.
    pub fn open_output(want: &StreamOptions, render: RenderFn, _m: Moved) -> Result<Box<dyn Device>, String> {
        let cb = io::Callbacks { render: Some(render), capture: None, moved: None };
        Ok(Box::new(CoreAudio(ca::Device::open(false, want.sample_rate, want.channels, latency(want.latency), cb)?)))
    }

    pub fn open_input(want: &StreamOptions, capture: CaptureFn, _m: Moved) -> Result<Box<dyn Device>, String> {
        let cb = io::Callbacks { render: None, capture: Some(capture), moved: None };
        Ok(Box::new(CoreAudio(ca::Device::open(true, want.sample_rate, want.channels, latency(want.latency), cb)?)))
    }

    pub fn available() -> bool {
        true
    }
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod imp {
    use super::{Device, Moved};
    use crate::{CaptureFn, Granted, Latency, RenderFn, StreamOptions};
    use rdil_sys::audio_io as io;
    use rdil_sys::linux::audio as lx;

    /// PipeWire, PulseAudio or ALSA: whichever answered.
    struct Linux(lx::Device);

    impl Device for Linux {
        fn granted(&self) -> Granted {
            let g = self.0.granted();
            Granted { sample_rate: g.sample_rate, channels: g.channels, buffer_frames: g.buffer_frames, latency_ms: g.latency_ms }
        }
        fn start(&self) {
            self.0.start();
        }
        fn stop(&self) {
            self.0.stop();
        }
        fn glitches(&self) -> u64 {
            self.0.glitches()
        }
    }

    fn open(input: bool, want: &StreamOptions, cb: io::Callbacks) -> Result<Box<dyn Device>, String> {
        let latency = match want.latency {
            Latency::Normal => io::Latency::Normal,
            Latency::Low => io::Latency::Low,
            Latency::PowerSaving => io::Latency::PowerSaving,
        };
        Ok(Box::new(Linux(lx::Device::open(input, want.sample_rate, want.channels, latency, cb)?)))
    }

    // The sound servers follow the default device themselves: `moved` is never heard.
    pub fn open_output(want: &StreamOptions, render: RenderFn, _m: Moved) -> Result<Box<dyn Device>, String> {
        open(false, want, io::Callbacks { render: Some(render), capture: None, moved: None })
    }

    pub fn open_input(want: &StreamOptions, capture: CaptureFn, _m: Moved) -> Result<Box<dyn Device>, String> {
        open(true, want, io::Callbacks { render: None, capture: Some(capture), moved: None })
    }

    pub fn available() -> bool {
        lx::available()
    }
}

#[cfg(not(any(windows, target_os = "android", target_os = "macos", target_os = "linux")))]
mod imp {
    use super::{Device, Moved};
    use crate::{CaptureFn, RenderFn, StreamOptions};

    const NONE: &str = "no audio backend on this platform yet (rdil-audio: Windows, Android, Linux and the Mac)";

    pub fn open_output(_want: &StreamOptions, _render: RenderFn, _m: Moved) -> Result<Box<dyn Device>, String> {
        Err(NONE.into())
    }
    pub fn open_input(_want: &StreamOptions, _capture: CaptureFn, _m: Moved) -> Result<Box<dyn Device>, String> {
        Err(NONE.into())
    }
    pub fn available() -> bool {
        false
    }
}

pub(crate) use imp::available;

pub(crate) fn open_output(want: &StreamOptions, render: crate::RenderFn, moved: Moved) -> Result<Box<dyn Device>, String> {
    imp::open_output(want, render, moved)
}

pub(crate) fn open_input(want: &StreamOptions, capture: CaptureFn, moved: Moved) -> Result<Box<dyn Device>, String> {
    imp::open_input(want, capture, moved)
}

/// Requests standing (DIL's test counts them so: review 2026-11-04g).
pub(crate) static FOCUS_HELD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Android's focus request (by usage); granted elsewhere, where nothing is ever heard.
pub(crate) fn focus_request(usage: Usage) -> bool {
    #[cfg(target_os = "android")]
    let ok = crate::focus_android::request(usage);
    #[cfg(not(target_os = "android"))]
    let ok = {
        let _ = usage;
        true
    };
    if ok {
        FOCUS_HELD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    ok
}

pub(crate) fn focus_abandon() {
    FOCUS_HELD.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    #[cfg(target_os = "android")]
    crate::focus_android::abandon();
}
