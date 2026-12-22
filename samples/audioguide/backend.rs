//! The audio guide's back end (DIL's src/studio.cpp, namespace `tapes`): the memo list,
//! keeping a take as Opus and sharing it as MP3 off the frame thread, and the tone the mixer
//! pulls on the audio thread. The screens reach it as crate::backend.

#![allow(dead_code, clippy::all)]

use crate::studio::{MemoRow, Studio};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

// ---- files ----

/// The app's files directory, kept for the worker (which has no context to ask).
thread_local! {
    static FILES: RefCell<String> = const { RefCell::new(String::new()) };
    static CACHE: RefCell<String> = const { RefCell::new(String::new()) };
}

fn memo_dir_in(files: &str) -> String {
    format!("{files}/memos")
}

fn memo_dir() -> String {
    FILES.with_borrow(|f| memo_dir_in(f))
}

/// under files_dir(), for share_file()
fn share_dir() -> &'static str {
    "share"
}

fn write_bytes(path: &str, bytes: &[u8]) -> bool {
    if let Some(dir) = std::path::Path::new(path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(path, bytes).is_ok()
}

fn clock_text(ms: i64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

// ---- the memo list ----

thread_local! {
    static MEMOS: rdil_ui::model::AppModelSlot<MemoRow> = const { std::cell::Cell::new(None) };
    /// encoding, off the frame thread
    static WORKER: RefCell<rdil_core::worker::SerialWorker> = RefCell::new(rdil_core::worker::SerialWorker::new());
}

fn post_work(f: impl FnOnce() + Send + 'static) {
    WORKER.with_borrow_mut(|w| w.post(f));
}

/// A memo's length, from the file: decoding is the honest way to know an Opus file's
/// length. Short memos, so it is cheap.
fn length_ms(file: &str) -> i64 {
    let Ok(src) = rdil_audio::open_source(file) else { return 0 };
    let Ok(mut dec) = rdil_audio::open_decoder(src) else { return 0 };
    let rate = dec.sample_rate();
    if rate <= 0 {
        return 0;
    }
    if dec.length() > 0 {
        return (dec.length() * 1000 / rate as u64) as i64;
    }
    let ch = dec.channels().max(1) as usize;
    let mut buf = vec![0f32; 4096 * ch];
    let mut frames = 0u64;
    loop {
        let n = dec.read(&mut buf, 4096);
        if n == 0 {
            break;
        }
        frames += n as u64;
    }
    (frames * 1000 / rate as u64) as i64
}

fn row_for(p: &std::path::Path, index: usize) -> MemoRow {
    let file = p.to_string_lossy().into_owned();
    let mut r = MemoRow { file: file.clone(), name: format!("Memo {index}"), length: clock_text(length_ms(&file)), ..MemoRow::default() };
    // The file's name is its date: memo-20261019-140512.opus.
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if stem.len() == 20 && stem.is_ascii() {
        r.date = format!("{}-{}-{} {}:{}", &stem[5..9], &stem[9..11], &stem[11..13], &stem[14..16], &stem[16..18]);
    }
    r
}

/// Reads the folder on the worker (lengths mean decoding), then hands the rows to the frame
/// thread, the only one that may touch a model or a global.
fn refresh(cx: &mut Cx) {
    let poster = rdil_core::PostHost::posted(cx).poster();
    let dir = memo_dir();
    post_work(move || {
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "opus")).collect()).unwrap_or_default();
        files.sort(); // by name, which is by date
        let mut rows: Vec<MemoRow> = files.iter().enumerate().map(|(i, f)| row_for(f, i + 1)).collect();
        rows.reverse(); // newest first
        poster.post(move |cx: &mut Cx| {
            let n = rows.len() as i32;
            rdil_ui::model::app_model(cx, &MEMOS).assign(rows);
            Studio::set_memo_count(cx, n);
        });
    });
}

fn new_memo_path() -> String {
    let t = rdil_text::date::now(); // (month() is 0..11, as DIL's date_month)
    format!("{}/memo-{:04}{:02}{:02}-{:02}{:02}{:02}.opus", memo_dir(), t.year(), t.month() + 1, t.day(), t.hours(), t.minutes(), t.seconds())
}

// ---- the tone: a voice the mixer pulls on the audio thread ----

/// The targets the frame thread writes (atomics: no lock may be taken on the audio
/// thread), as f32 bits.
struct ToneTargets {
    hz: AtomicU32,
    gain: AtomicU32,
}

/// A sine with a soft edge: pull() glides towards the targets, so a slider dragged never
/// clicks.
struct ToneVoice {
    t: Arc<ToneTargets>,
    phase: f64,
    hz: f32,
    /// fades in from silence
    gain: f32,
}

const RATE: i32 = 48000; // the mixer resamples to the device's

impl rdil_audio::mixer::Voice for ToneVoice {
    fn sample_rate(&self) -> i32 {
        RATE
    }

    fn channels(&self) -> i32 {
        1
    }

    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        let want_hz = f32::from_bits(self.t.hz.load(Ordering::Relaxed));
        let want_gain = f32::from_bits(self.t.gain.load(Ordering::Relaxed));
        let two_pi = 2.0 * 3.14159265358979;
        for o in out.iter_mut().take(frames) {
            self.hz += (want_hz - self.hz) * 0.001; // ~20 ms glide at 48 kHz
            self.gain += (want_gain - self.gain) * 0.001;
            self.phase += two_pi * self.hz as f64 / RATE as f64;
            if self.phase > two_pi {
                self.phase -= two_pi;
            }
            *o = self.gain * self.phase.sin() as f32;
        }
        frames // never ends by itself: stop() ends it
    }
}

thread_local! {
    static TONE: RefCell<Option<Arc<ToneTargets>>> = const { RefCell::new(None) };
    static TONE_ID: std::cell::Cell<rdil_audio::mixer::VoiceId> = const { std::cell::Cell::new(0) };
}

// ---- what the screens call ----

pub fn ensure(cx: &mut Cx) {
    thread_local! {
        static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if DONE.with(|d| d.replace(true)) {
        return;
    }
    FILES.with_borrow_mut(|f| *f = rdil_ui::screen::platform::files_dir(cx).to_string());
    CACHE.with_borrow_mut(|c| *c = rdil_ui::screen::platform::cache_dir(cx).to_string());
    let _ = std::fs::create_dir_all(memo_dir());
    let take = CACHE.with_borrow(|c| format!("{c}/take.wav"));
    Studio::set_record_path(cx, take);
    refresh(cx);
}

pub fn memos(cx: &mut Cx) -> Option<rdil_ui::model::ModelId<MemoRow>> {
    ensure(cx); // the preview reaches the app's code through this first
    rdil_ui::model::app_model(cx, &MEMOS).id()
}

pub fn keep_take(cx: &mut Cx, wav: &str) {
    if wav.is_empty() {
        return;
    }
    // Its own name, so the next take cannot write over it while it encodes.
    let mine = CACHE.with_borrow(|c| format!("{c}/encoding.wav"));
    if std::fs::rename(wav, &mine).is_err() {
        return;
    }
    Studio::set_encoding(cx, true);
    let out = new_memo_path();
    let poster = rdil_core::PostHost::posted(cx).poster();
    post_work(move || {
        // Off the frame thread: decode the WAV, encode it as Opus, write it.
        let r = rdil_audio::open_source(&mine)
            .and_then(rdil_audio::codec::decode_all)
            .and_then(|(pcm, rate, ch)| if pcm.is_empty() { Err(String::new()) } else { Ok((pcm, rate, ch)) })
            .and_then(|(pcm, rate, ch)| {
                // 16 kHz mono, 24 kbit/s: speech
                let ogg = rdil_audio::codec::encode_opus(&pcm, pcm.len() / ch.max(1) as usize, rate, ch, &rdil_audio::codec::OpusOptions::default())?;
                if write_bytes(&out, &ogg) { Ok(()) } else { Err("the memo could not be written".to_string()) }
            });
        let _ = std::fs::remove_file(&mine);
        // Back to the frame thread for everything the screens see.
        poster.post(move |cx: &mut Cx| {
            Studio::set_encoding(cx, false);
            if let Err(e) = r {
                rdil_ui::toast::show(cx, &format!("Couldn't keep the memo: {}", if e.is_empty() { "nothing recorded" } else { &e }), 0);
            }
            refresh(cx);
        });
    });
}

pub fn delete_memo(cx: &mut Cx, file: &str) {
    let _ = std::fs::remove_file(file);
    refresh(cx);
}

/// As MP3, through the share sheet: Opus is small, but not every app on the other side
/// plays it.
pub fn share_memo(cx: &mut Cx, file: &str) {
    let poster = rdil_core::PostHost::posted(cx).poster();
    let (file, files) = (file.to_string(), FILES.with_borrow(|f| f.clone()));
    post_work(move || {
        let stem = std::path::Path::new(&file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let rel = format!("{}/{stem}.mp3", share_dir());
        let r = rdil_audio::open_source(&file)
            .and_then(rdil_audio::codec::decode_all)
            .and_then(|(pcm, rate, ch)| rdil_audio::codec::encode_mp3(&pcm, pcm.len() / ch.max(1) as usize, rate, ch, &rdil_audio::codec::Mp3Options::default()))
            .and_then(|mp3| if write_bytes(&format!("{files}/{rel}"), &mp3) { Ok(()) } else { Err(String::new()) });
        poster.post(move |cx: &mut Cx| {
            let shared = r.is_ok() && rdil_ui::screen::platform::share_file(cx, &rel, "audio/mpeg", "");
            if !shared {
                let e = r.err().filter(|e| !e.is_empty()).unwrap_or_else(|| "Couldn't share the memo".to_string());
                rdil_ui::toast::show(cx, &e, 0);
            }
        });
    });
}

pub fn tone_start(cx: &mut Cx, hz: f64, gain: f64) {
    let id = TONE_ID.with(std::cell::Cell::get);
    if id != 0 && rdil_audio::mixer::active(id) {
        return tone_set(hz, gain);
    }
    let t = Arc::new(ToneTargets { hz: AtomicU32::new(440f32.to_bits()), gain: AtomicU32::new(0.2f32.to_bits()) });
    TONE.with_borrow_mut(|g| *g = Some(t.clone()));
    tone_set(hz, gain);
    let poster = rdil_core::PostHost::posted(cx).poster();
    let id = rdil_audio::mixer::play(
        Box::new(ToneVoice { t, phase: 0.0, hz: 440.0, gain: 0.0 }),
        1.0,
        Some(Box::new(move || {
            // On the frame thread, once the voice is gone (stopped, or the output could not
            // keep it).
            TONE_ID.with(|c| c.set(0));
            poster.post(|cx: &mut Cx| Studio::set_tone_on(cx, false));
        })),
    );
    TONE_ID.with(|c| c.set(id));
    Studio::set_tone_on(cx, id != 0);
    if id == 0 {
        rdil_ui::toast::show(cx, &format!("No audio output: {}", rdil_audio::mixer::error()), 0);
    }
}

pub fn tone_stop() {
    let id = TONE_ID.with(std::cell::Cell::get);
    if id != 0 {
        rdil_audio::mixer::stop(id); // fades out over a few ms
    }
}

pub fn tone_set(hz: f64, gain: f64) {
    TONE.with_borrow(|g| {
        if let Some(t) = g {
            t.hz.store((hz as f32).to_bits(), Ordering::Relaxed);
            t.gain.store((gain as f32).to_bits(), Ordering::Relaxed);
        }
    });
}

pub fn set_low_latency(on: bool) {
    let mut o = rdil_audio::mixer::options();
    o.latency = if on { rdil_audio::Latency::Low } else { rdil_audio::Latency::Normal };
    rdil_audio::mixer::set_options(o); // an open stream reopens at once; voices carry on
}

pub fn device_line() -> String {
    let g = rdil_audio::mixer::granted();
    if g.sample_rate == 0 {
        let e = rdil_audio::mixer::error();
        return if e.is_empty() { "output closed (it opens with the next sound)".to_string() } else { format!("no output: {e}") };
    }
    format!("{} Hz, {} ch, {} frames a callback, {:.1} ms latency, {} underruns", g.sample_rate, g.channels, g.buffer_frames, g.latency_ms, rdil_audio::mixer::underruns())
}
