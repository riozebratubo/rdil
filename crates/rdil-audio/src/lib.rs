//! rdil-audio: sound out, and sound in (DIL's dil/audio; the app's
//! AUDIO, the facade's `audio` feature and its codec words).
//!
//! Two layers, so a synthesizer and a button click are both at home:
//!
//! - [`Out`] / [`In`]: the callback streams. The app fills (or reads) interleaved float
//!   frames on a high-priority thread the backend owns. What is asked for -- rate, channels,
//!   a latency class -- is a wish; what was granted is readable once the stream is open.
//! - [`mixer`]: one shared Out that any number of voices play through, each with its own
//!   gain, pause and rate (a voice at 44.1 kHz on a 48 kHz device is resampled).
//!   [`Player`] and [`Clip`] sit on it, and so do the Audio, MediaPlayer and SoundEffect
//!   elements ([`objects`]).
//!
//! Backends: WASAPI on Windows (rdil-sys's wasapi.rs), AAudio on Android 8.0+
//! (rdil-sys's android/aaudio.rs), and behind it, with the `opensl` feature, OpenSL ES for
//! Android 7 (android/opensl.rs); Android's audio focus (focus_android.rs). CoreAudio
//! (macOS, iOS) and PipeWire / PulseAudio / ALSA (Linux) are owed: there
//! can_play() is false and every open says so.
//!
//! WAV is always decoded; each other format is its own feature (mp3, ogg, flac, opus;
//! mp3enc and opus encode; record captures).
//!
//! Threads: Out's and In's callbacks run on the audio thread (no locks, no allocation,
//! no I/O there). Everything else is frame-thread API unless it says otherwise, and every
//! other callback runs on the frame thread -- which needs [`install`] (the app's start-up
//! does it; a test calls it with its context).

mod backend;
#[cfg(target_os = "android")]
mod focus_android;
pub mod codec;
pub mod decode;
pub mod dsp;
pub mod mixer;
pub mod objects;
mod clip;
mod player;
mod record;

pub use clip::{Clip, ClipStatus};
pub use decode::{Decoder, Format, Reader, formats, memory_reader, open_decoder, open_source, sniff};
pub use player::{Player, PlayerState, PlayerStatus};
pub use record::Recorder;

use rdil_core::post::Poster;
use rdil_ui::Cx;
use std::cell::Cell;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Latency {
    /// the platform's default buffer: right for music and UI sounds
    #[default]
    Normal,
    /// as small as the device goes: an instrument, a metronome
    Low,
    /// larger buffers, fewer wake-ups: long playback in the background
    PowerSaving,
}

/// What the sound is for: Android routes and mixes by it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Usage {
    #[default]
    Media,
    Alarm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamOptions {
    /// 0: the device's own rate
    pub sample_rate: i32,
    /// 1 or 2 (a device with more is downmixed to these)
    pub channels: i32,
    pub latency: Latency,
    pub usage: Usage,
}

impl Default for StreamOptions {
    fn default() -> StreamOptions {
        StreamOptions { sample_rate: 0, channels: 2, latency: Latency::Normal, usage: Usage::Media }
    }
}

/// What a stream got: the numbers the callback works in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Granted {
    pub sample_rate: i32,
    pub channels: i32,
    /// frames per callback, as the backend reported it
    pub buffer_frames: i32,
    /// the backend's estimate, from write to speaker (or mic to read)
    pub latency_ms: f64,
}

/// Fills `frames` interleaved frames of `channels` samples in [-1, 1]; every sample.
pub type RenderFn = Box<dyn FnMut(&mut [f32], usize, usize) + Send>;
/// Hears `frames` interleaved frames the microphone captured.
pub type CaptureFn = Box<dyn FnMut(&[f32], usize, usize) + Send>;

const SCRATCH_FRAMES: usize = 4096;

thread_local! {
    /// the rate the callback on this thread runs at (callback_rate())
    static T_RATE: Cell<i32> = const { Cell::new(0) };
}

/// Inside a render or capture callback: the rate it runs at (it can change when the
/// stream follows a device change). 0 anywhere else.
pub fn callback_rate() -> i32 {
    T_RATE.with(Cell::get)
}

pub(crate) fn set_callback_rate(rate: i32) {
    T_RATE.with(|r| r.set(rate));
}

pub(crate) fn clamp_sample(s: f32) -> f32 {
    s.clamp(-1.0, 1.0)
}

/// A stream's numbers, shared with its callback.
#[derive(Default)]
struct Shared {
    want_channels: usize,
    rate: AtomicI32,
    buffer_frames: AtomicI32,
    latency_us: AtomicI32,
    frames: AtomicU64,
    reopened: AtomicI32,
}

impl Shared {
    fn take(&self, g: Granted) {
        self.rate.store(g.sample_rate, Ordering::Release);
        self.buffer_frames.store(g.buffer_frames, Ordering::Relaxed);
        self.latency_us.store((g.latency_ms * 1000.0) as i32, Ordering::Relaxed);
    }

    fn granted(&self) -> Granted {
        Granted { sample_rate: self.rate.load(Ordering::Acquire), channels: self.want_channels as i32, buffer_frames: self.buffer_frames.load(Ordering::Relaxed), latency_ms: f64::from(self.latency_us.load(Ordering::Relaxed)) / 1000.0 }
    }
}

struct Stream {
    sh: Arc<Shared>,
    dev: Option<Box<dyn backend::Device>>,
    error: String,
}

/// A device's channels spread from the stream's (downmixed to one, the first two kept).
fn spread(src: &[f32], src_ch: usize, dst: &mut [f32], dst_ch: usize, frames: usize) {
    for f in 0..frames {
        let s = &src[f * src_ch..f * src_ch + src_ch];
        let d = &mut dst[f * dst_ch..f * dst_ch + dst_ch];
        if dst_ch == 1 {
            d[0] = s.iter().sum::<f32>() / src_ch as f32;
            continue;
        }
        d[0] = s[0];
        d[1] = if src_ch > 1 { s[1] } else { s[0] };
        for x in d.iter_mut().skip(2) {
            *x = 0.0;
        }
    }
}

/// The device's channels gathered into the stream's.
fn gather(src: &[f32], src_ch: usize, dst: &mut [f32], dst_ch: usize, frames: usize) {
    for f in 0..frames {
        let s = &src[f * src_ch..];
        let (l, r) = (s[0], if src_ch > 1 { s[1] } else { s[0] });
        if dst_ch == 1 {
            dst[f] = 0.5 * (l + r);
        } else {
            dst[f * 2] = l;
            dst[f * 2 + 1] = r;
        }
    }
}

fn open_stream(o: &StreamOptions, render: Option<RenderFn>, capture: Option<CaptureFn>) -> Stream {
    let want = if o.channels == 1 { 1 } else { 2 };
    let sh = Arc::new(Shared { want_channels: want, ..Default::default() });
    let options = StreamOptions { channels: want as i32, ..*o };
    let moved: Box<dyn FnMut(Granted) + Send> = {
        let sh = sh.clone();
        Box::new(move |g| {
            sh.take(g);
            sh.reopened.fetch_add(1, Ordering::Relaxed);
        })
    };
    let dev = if let Some(mut r) = render {
        let sh = sh.clone();
        let mut scratch = vec![0.0f32; SCRATCH_FRAMES * 2];
        backend::open_output(
            &options,
            Box::new(move |out: &mut [f32], frames: usize, channels: usize| {
                let rate = sh.rate.load(Ordering::Relaxed);
                set_callback_rate(rate);
                if rate <= 0 {
                    out[..frames * channels].fill(0.0);
                    return;
                }
                if channels == sh.want_channels {
                    r(out, frames, channels);
                } else {
                    let mut done = 0;
                    while done < frames {
                        let n = (frames - done).min(SCRATCH_FRAMES);
                        r(&mut scratch[..n * sh.want_channels], n, sh.want_channels);
                        spread(&scratch, sh.want_channels, &mut out[done * channels..], channels, n);
                        done += n;
                    }
                }
                sh.frames.fetch_add(frames as u64, Ordering::Relaxed);
            }),
            moved,
        )
    } else if let Some(mut c) = capture {
        let sh = sh.clone();
        let mut scratch = vec![0.0f32; SCRATCH_FRAMES * 2];
        backend::open_input(
            &options,
            Box::new(move |input: &[f32], frames: usize, channels: usize| {
                let rate = sh.rate.load(Ordering::Relaxed);
                set_callback_rate(rate);
                if rate <= 0 {
                    return;
                }
                if channels == sh.want_channels {
                    c(input, frames, channels);
                } else {
                    let mut done = 0;
                    while done < frames {
                        let n = (frames - done).min(SCRATCH_FRAMES);
                        gather(&input[done * channels..], channels, &mut scratch, sh.want_channels, n);
                        c(&scratch[..n * sh.want_channels], n, sh.want_channels);
                        done += n;
                    }
                }
                sh.frames.fetch_add(frames as u64, Ordering::Relaxed);
            }),
            moved,
        )
    } else {
        Err("not open".into())
    };
    match dev {
        Ok(d) => {
            sh.take(d.granted());
            Stream { sh, dev: Some(d), error: String::new() }
        }
        Err(e) => Stream { sh, dev: None, error: if e.is_empty() { "no audio device".into() } else { e } },
    }
}

/// The output stream. A handle: copies share one stream, which closes when the last
/// handle goes (or on close()). Opened started.
#[derive(Clone, Default)]
pub struct Out {
    s: Option<Arc<Mutex<Stream>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Out {
    /// Opens the default output device; check valid(), error() says why not. A device
    /// that goes away is followed (reopened() moves, granted() may change).
    pub fn open(options: &StreamOptions, render: RenderFn) -> Out {
        Out { s: Some(Arc::new(Mutex::new(open_stream(options, Some(render), None)))) }
    }
    pub fn valid(&self) -> bool {
        self.s.as_ref().is_some_and(|s| lock(s).dev.is_some())
    }
    pub fn error(&self) -> String {
        self.s.as_ref().map_or_else(|| "not open".into(), |s| lock(s).error.clone())
    }
    pub fn granted(&self) -> Granted {
        self.s.as_ref().filter(|_| self.valid()).map_or_else(Granted::default, |s| lock(s).sh.granted())
    }
    /// Stops the callback without closing (pause), and starts it again.
    pub fn stop(&self) {
        if let Some(s) = &self.s
            && let Some(d) = lock(s).dev.as_ref()
        {
            d.stop();
        }
    }
    pub fn start(&self) {
        if let Some(s) = &self.s
            && let Some(d) = lock(s).dev.as_ref()
        {
            d.start();
        }
    }
    pub fn close(&mut self) {
        self.s = None;
    }
    /// Times the callback found nothing ready and the device played silence.
    pub fn underruns(&self) -> u64 {
        self.s.as_ref().and_then(|s| lock(s).dev.as_ref().map(|d| d.glitches())).unwrap_or(0)
    }
    /// Frames handed to the device since open.
    pub fn frames(&self) -> u64 {
        self.s.as_ref().map_or(0, |s| lock(s).sh.frames.load(Ordering::Relaxed))
    }
    /// Times the stream followed a device change.
    pub fn reopened(&self) -> i32 {
        self.s.as_ref().map_or(0, |s| lock(s).sh.reopened.load(Ordering::Relaxed))
    }
}

/// The input stream: the default microphone (the `record` feature). The same shape.
#[derive(Clone, Default)]
pub struct In {
    s: Option<Arc<Mutex<Stream>>>,
}

impl In {
    pub fn open(options: &StreamOptions, capture: CaptureFn) -> In {
        if !cfg!(feature = "record") {
            let sh = Arc::new(Shared::default());
            return In { s: Some(Arc::new(Mutex::new(Stream { sh, dev: None, error: "recording is not in this build (AUDIO record)".into() }))) };
        }
        In { s: Some(Arc::new(Mutex::new(open_stream(options, None, Some(capture))))) }
    }
    pub fn valid(&self) -> bool {
        self.s.as_ref().is_some_and(|s| lock(s).dev.is_some())
    }
    pub fn error(&self) -> String {
        self.s.as_ref().map_or_else(|| "not open".into(), |s| lock(s).error.clone())
    }
    pub fn granted(&self) -> Granted {
        self.s.as_ref().filter(|_| self.valid()).map_or_else(Granted::default, |s| lock(s).sh.granted())
    }
    pub fn stop(&self) {
        if let Some(s) = &self.s
            && let Some(d) = lock(s).dev.as_ref()
        {
            d.stop();
        }
    }
    pub fn start(&self) {
        if let Some(s) = &self.s
            && let Some(d) = lock(s).dev.as_ref()
        {
            d.start();
        }
    }
    pub fn close(&mut self) {
        self.s = None;
    }
    /// Captured frames dropped because the callback was late.
    pub fn overruns(&self) -> u64 {
        self.s.as_ref().and_then(|s| lock(s).dev.as_ref().map(|d| d.glitches())).unwrap_or(0)
    }
    pub fn frames(&self) -> u64 {
        self.s.as_ref().map_or(0, |s| lock(s).sh.frames.load(Ordering::Relaxed))
    }
}

/// For tests: focus requests standing with the platform.
#[doc(hidden)]
pub fn focus_held() -> i32 {
    backend::FOCUS_HELD.load(Ordering::Relaxed)
}

/// Whether the backend can open a device at all.
pub fn can_play() -> bool {
    backend::available()
}

/// Whether this build can record (`record`) and the backend can open a device.
pub fn can_record() -> bool {
    cfg!(feature = "record") && backend::available()
}

// ---- the frame thread ----

static POSTER: Mutex<Option<Poster<Cx>>> = Mutex::new(None);

/// At start (dil_init_modules), or a test's: what reaches the frame thread from the
/// audio and decoding threads, and the mixer's frame task.
pub fn install(cx: &mut Cx) {
    *lock(&POSTER) = Some(rdil_core::PostHost::posted(cx).poster());
    rdil_core::FrameHost::frame_tasks(cx).add(|_cx| mixer::drain());
}

/// Runs `f` on the frame thread at the next frame (dil::post). Nothing without install().
pub(crate) fn post(f: impl FnOnce(&mut Cx) + Send + 'static) {
    if let Some(p) = lock(&POSTER).as_ref() {
        p.post(f);
    }
}

/// Wakes the host for a frame (the mixer retired a voice): no allocation.
pub(crate) fn wake_host() {
    if let Some(p) = lock(&POSTER).as_ref() {
        p.wake();
    }
}

/// Frame-thread callbacks held by number, for what other threads hand back by number.
pub(crate) mod held {
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static HELD: RefCell<HashMap<u64, Box<dyn FnOnce()>>> = RefCell::new(HashMap::new());
    }

    /// Unique in the process: a number handed back on another thread (a context gone,
    /// its voices drained by the next) finds nothing rather than someone else's callback.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

    pub fn keep(f: Box<dyn FnOnce()>) -> u64 {
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        HELD.with(|h| h.borrow_mut().insert(id, f));
        id
    }

    /// Runs and forgets it.
    pub fn run(id: u64) {
        let f = HELD.with(|h| h.borrow_mut().remove(&id));
        if let Some(f) = f {
            f();
        }
    }
}

/// Android's audio focus, iOS's interruptions; nothing elsewhere (the calls succeed and
/// nothing is ever heard).
pub mod focus {
    use std::cell::RefCell;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Change {
        Gained,
        Lost,
        LostTransient,
        LostTransientCanDuck,
    }

    type Holder = (i32, Box<dyn FnMut(Change)>);

    thread_local! {
        static HOLDERS: RefCell<Vec<Holder>> = const { RefCell::new(Vec::new()) };
        static NEXT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    }

    /// Asks for focus for media playback; `on_change` runs on the frame thread while the
    /// request stands. An id for abandon(), 0 when refused.
    pub fn request(on_change: impl FnMut(Change) + 'static) -> i32 {
        let empty = HOLDERS.with(|h| h.borrow().is_empty());
        if empty && !super::backend::focus_request(super::mixer::options().usage) {
            return 0;
        }
        let id = NEXT.with(|n| {
            n.set(n.get() + 1);
            n.get()
        });
        HOLDERS.with(|h| h.borrow_mut().push((id, Box::new(on_change))));
        id
    }

    pub fn abandon(id: i32) {
        let now_empty = HOLDERS.with(|h| {
            let mut h = h.borrow_mut();
            let before = h.len();
            h.retain(|x| x.0 != id);
            before != h.len() && h.is_empty()
        });
        if now_empty {
            super::backend::focus_abandon();
        }
    }

    /// What the backend heard, on the frame thread.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn notify(c: Change) {
        let ids: Vec<i32> = HOLDERS.with(|h| h.borrow().iter().map(|x| x.0).collect());
        for id in ids {
            let f = HOLDERS.with(|h| h.borrow_mut().iter_mut().find(|x| x.0 == id).map(|x| std::mem::replace(&mut x.1, Box::new(|_| {}))));
            if let Some(mut f) = f {
                f(c);
                HOLDERS.with(|h| {
                    if let Some(x) = h.borrow_mut().iter_mut().find(|x| x.0 == id) {
                        x.1 = f;
                    }
                });
            }
        }
    }
}
