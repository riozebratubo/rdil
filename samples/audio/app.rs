//! The C++ namespace `app` of audiosample, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

// What the screen and the audio thread share of the metronome (DIL's atomics on the Voice
// itself: in rdil the mixer owns the voice, so they live beside it).
pub struct Beat {
    pub bpm: std::sync::atomic::AtomicI32,
    pub beats_per_bar: std::sync::atomic::AtomicI32,
    /// clicks so far, for the screen's light
    pub beats: std::sync::atomic::AtomicI64,
}

/// C++: `app::Metronome` (finished by hand): a click every beat, the first of each bar
/// higher, rendered straight into the mixer at the device's rate, so the beat never drifts
/// with the frame rate.
pub struct Metronome {
    rate: i32,
    shared: std::sync::Arc<Beat>,
    since: i64,
    accent: bool,
}

impl Metronome {
    pub fn new(rate: i32, shared: std::sync::Arc<Beat>) -> Metronome {
        // (the first pull clicks at once)
        Metronome { rate, shared, since: 1 << 30, accent: true }
    }
}

impl rdil_audio::mixer::Voice for Metronome {
    fn sample_rate(&self) -> i32 {
        self.rate
    }

    fn channels(&self) -> i32 {
        1
    }

    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        use std::sync::atomic::Ordering::Relaxed;
        let bpm = self.shared.bpm.load(Relaxed);
        let period = (60.0 * self.rate as f64 / if bpm > 0 { bpm } else { 1 } as f64) as i64;
        let rate = self.rate as i64;
        for o in out.iter_mut().take(frames) {
            if self.since >= period {
                self.since = 0;
                let b = self.shared.beats.fetch_add(1, Relaxed);
                let per_bar = self.shared.beats_per_bar.load(Relaxed);
                self.accent = b % (if per_bar > 0 { per_bar } else { 4 }) as i64 == 0;
            }
            let mut s = 0.0f32;
            let click = rate / 50; // 20 ms
            if self.since < click {
                let f = if self.accent { 1760.0 } else { 1320.0 };
                let env = (-(self.since as f64) / (rate as f64 * 0.004)).exp();
                s = (0.6 * env * (2.0 * 3.14159265358979 * f * self.since as f64 / rate as f64).sin()) as f32;
            }
            *o = s;
            self.since += 1;
        }
        frames
    }
}

/// C++: `app::MetronomeState`, the static `metronome()` handed out (finished by hand).
#[derive(Default)]
pub struct MetronomeState {
    pub voice: Option<std::sync::Arc<Beat>>,
    pub id: rdil_audio::mixer::VoiceId,
}

thread_local! {
    pub static METRONOME: std::cell::RefCell<MetronomeState> = std::cell::RefCell::new(MetronomeState::default());
}

/// C++: `app::metronome_start` (finished by hand)
pub fn metronome_start(bpm: i32) {
    use std::sync::atomic::Ordering::Relaxed;
    let playing = METRONOME.with_borrow(|m| (m.id != 0 && rdil_audio::mixer::active(m.id)).then(|| m.voice.clone()).flatten());
    if let Some(v) = playing {
        v.bpm.store(bpm, Relaxed);
        return;
    }
    // Low latency for an instrument: the shared stream is asked for it from the next open
    // on.
    let mut o = rdil_audio::StreamOptions::default();
    o.latency = rdil_audio::Latency::Low;
    rdil_audio::mixer::set_options(o.clone());
    let rate: i32 = rdil_audio::mixer::granted().sample_rate;
    let shared = std::sync::Arc::new(Beat { bpm: std::sync::atomic::AtomicI32::new(bpm), beats_per_bar: std::sync::atomic::AtomicI32::new(4), beats: std::sync::atomic::AtomicI64::new(0) });
    let voice = Metronome::new(if rate > 0 { rate } else { 48000 }, shared.clone());
    let id = rdil_audio::mixer::play(Box::new(voice), 1.0, None);
    METRONOME.with_borrow_mut(|m| {
        m.voice = Some(shared);
        m.id = id;
    });
}

/// C++: `app::metronome_stop` (finished by hand)
pub fn metronome_stop() {
    METRONOME.with_borrow_mut(|m| {
        if m.id != 0 {
            rdil_audio::mixer::stop(m.id);
        }
        m.id = 0;
    });
}

/// C++: `app::metronome_bpm` (finished by hand)
pub fn metronome_bpm(bpm: i32) {
    METRONOME.with_borrow(|m| {
        if let Some(v) = &m.voice {
            v.bpm.store(bpm, std::sync::atomic::Ordering::Relaxed);
        }
    });
}

/// C++: `app::metronome_beat` (finished by hand)
pub fn metronome_beat() -> i32 {
    METRONOME.with_borrow(|m| m.voice.as_ref().map_or(0, |v| v.beats.load(std::sync::atomic::Ordering::Relaxed) as i32))
}

/// C++: `app::device_line` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn device_line() -> String {
    let mut g = rdil_audio::mixer::granted();
    if g.sample_rate == 0 {
        let mut e: String = rdil_audio::mixer::error();
        return if e.is_empty() { "output closed (opens with the next sound)".to_string() } else { format!("no output: {}", &e) };
    }
    let mut buf: String = String::new();
    buf = format!("{} Hz, {} ch, burst {} frames, latency {:.1} ms, underruns {}", g.sample_rate, g.channels, g.buffer_frames, g.latency_ms, rdil_audio::mixer::underruns());
    return buf.clone();
}
