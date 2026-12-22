//! DIL's tests/media-audio/audio_dtest.cpp against rdil-audio: the decoders against
//! libsndfile's decode of the reference files (tests/media-audio/refs, make_refs.py:
//! bit-exact for WAV and FLAC, by SNR for Vorbis and MP3), the resampler, the mixer and
//! Player and Clip offline (the mixer renders into a buffer the test pulls), and the
//! device: a silent stream here; the audible cases (a sine, two WAVs through the mixer)
//! only with RDIL_AUDIO_AUDIBLE=1.
//!
//!   cargo test -p rdil-audio --features mp3,ogg,flac,opus,mp3enc,record --test audio
//!
//! The mixer is one per process: each case holds a lock for its whole run.

use rdil_audio::mixer::{self, Voice};
use rdil_audio::{Clip, ClipStatus, Latency, Out, Player, PlayerState, PlayerStatus, StreamOptions, decode, dsp};
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

static SERIAL: Mutex<()> = Mutex::new(());

fn refs() -> String {
    format!("{}/../../from-dil/tests/media-audio/refs/", env!("CARGO_MANIFEST_DIR"))
}

fn scratch(name: &str) -> String {
    let d = std::env::temp_dir().join("rdil-audio-test");
    let _ = std::fs::create_dir_all(&d);
    d.join(name).to_string_lossy().into_owned()
}

/// A context the posts and the mixer's drain run on, as a host's loop.
struct Rig {
    cx: Cx,
    _g: MutexGuard<'static, ()>,
}

impl Rig {
    fn new() -> Rig {
        let g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let mut cx = Cx::new();
        rdil_audio::install(&mut cx);
        Rig { cx, _g: g }
    }

    /// The mixer offline at `rate`/`ch`, with what an earlier case left fading out of it
    /// rendered away (cases run in any order here; DIL's in the file's).
    fn offline(&mut self, rate: i32, ch: i32) {
        mixer::use_offline(rate, ch);
        let mut buf = vec![0.0f32; 512 * ch as usize];
        for _ in 0..4 {
            mixer::render_offline(&mut buf, 512);
        }
        self.frame();
    }

    fn frame(&mut self) {
        rdil_core::post::run_posted(&mut self.cx);
        rdil_core::frame::run_frame_tasks(&mut self.cx);
        rdil_core::timer::run_due_timers(&mut self.cx);
    }

    fn until(&mut self, ms: u64, done: impl Fn() -> bool) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.frame();
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.frame();
        done()
    }

    /// Renders (512 frames a block) until `stop`, or `max` frames.
    fn render(&mut self, out: &mut Vec<f32>, max: usize, ch: usize, stop: impl Fn() -> bool) {
        let mut buf = vec![0.0f32; 512 * ch];
        let mut n = 0;
        while n < max && !stop() {
            mixer::render_offline(&mut buf, 512);
            out.extend_from_slice(&buf);
            n += 512;
            self.frame();
            // the decoder keeps up
            std::thread::sleep(Duration::from_micros(300));
        }
    }
}

fn read_f32(path: &str) -> Vec<f32> {
    std::fs::read(path).unwrap_or_default().chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn decode_all(source: &str) -> Result<(Vec<f32>, i32, i32), String> {
    rdil_audio::codec::decode_all(decode::open_source(source)?)
}

/// SNR in dB of `got` against `want`, at the best offset within +-span frames.
fn best_snr(got: &[f32], want: &[f32], ch: usize, span: i64) -> (f64, i64) {
    let (nw, ng) = ((want.len() / ch) as i64, (got.len() / ch) as i64);
    let (mut best, mut at) = (-1e9, 0);
    for off in -span..=span {
        let (mut sig, mut err, mut count) = (0.0f64, 0.0f64, 0i64);
        let mut i = 0;
        while i < nw {
            let j = i + off;
            if j >= 0 && j < ng {
                for c in 0..ch {
                    let (w, g) = (f64::from(want[i as usize * ch + c]), f64::from(got[j as usize * ch + c]));
                    sig += w * w;
                    err += (w - g) * (w - g);
                }
                count += 1;
            }
            i += 7;
        }
        if count < nw / 14 || sig == 0.0 {
            continue;
        }
        let snr = 10.0 * (sig / (err + 1e-20)).log10();
        if snr > best {
            best = snr;
            at = off;
        }
    }
    (best, at)
}

fn write_tone_wav(name: &str, rate: i32, ch: usize, seconds: f64, freq: f64, amp: f32) -> String {
    let n = (f64::from(rate) * seconds) as usize;
    let mut bytes = Vec::with_capacity(n * ch * 2);
    for i in 0..n {
        let v = (32767.0 * f64::from(amp) * (2.0 * std::f64::consts::PI * freq * i as f64 / f64::from(rate)).sin()).round() as i16;
        for _ in 0..ch {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    let path = scratch(name);
    assert!(rdil_wav::write_wav_file(&path, &bytes, n, ch, rate as u32, rdil_wav::Format::Pcm16));
    path
}

struct ConstVoice {
    rate: i32,
    ch: i32,
    v: f32,
    left: usize,
}

impl Voice for ConstVoice {
    fn sample_rate(&self) -> i32 {
        self.rate
    }
    fn channels(&self) -> i32 {
        self.ch
    }
    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        let n = frames.min(self.left);
        out[..n * self.ch as usize].fill(self.v);
        self.left -= n;
        n
    }
}

struct SineVoice {
    rate: i32,
    freq: f64,
    left: usize,
    t: u64,
}

impl Voice for SineVoice {
    fn sample_rate(&self) -> i32 {
        self.rate
    }
    fn channels(&self) -> i32 {
        1
    }
    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        let n = frames.min(self.left);
        for o in &mut out[..n] {
            *o = (2.0 * std::f64::consts::PI * self.freq * self.t as f64 / f64::from(self.rate)).sin() as f32;
            self.t += 1;
        }
        self.left -= n;
        n
    }
}

/// Goertzel power at `freq` over `x`, normalised to a full-scale sine's.
fn tone_level(x: &[f32], n: usize, stride: usize, freq: f64, rate: i32) -> f64 {
    let w = 2.0 * std::f64::consts::PI * freq / f64::from(rate);
    let k = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for i in 0..n {
        let s = f64::from(x[i * stride]) + k * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let p = s1 * s1 + s2 * s2 - k * s1 * s2;
    2.0 * p.sqrt() / n as f64
}

fn counter() -> (Rc<Cell<i32>>, impl FnMut() + 'static) {
    let c = Rc::new(Cell::new(0));
    let c2 = c.clone();
    (c, move || c2.set(c2.get() + 1))
}

// ---- decode ----

#[test]
fn decode_every_reference() {
    let text = std::fs::read_to_string(format!("{}refs.txt", refs())).expect("tests/media-audio/refs/refs.txt");
    let mut n = 0;
    for line in text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let w: Vec<&str> = line.split_whitespace().collect();
        let (name, rate, ch, frames, check) = (w[0], w[1].parse::<i32>().unwrap(), w[2].parse::<i32>().unwrap(), w[3].parse::<i64>().unwrap(), w[4]);
        let (got, r, c) = decode_all(&format!("{}{name}", refs())).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((r, c), (rate, ch), "{name}");
        let want = read_f32(&format!("{}{name}.f32", refs()));
        if check == "exact" {
            assert_eq!((got.len() / ch as usize) as i64, frames, "{name}");
            let worst = want.iter().zip(&got).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            // libsndfile reads 24/32-bit through doubles: a last-bit difference in float
            assert!(worst <= 1e-6, "{name}: largest difference {worst}");
        } else {
            let (snr, at) = best_snr(&got, &want, ch as usize, 2400);
            let need = if check == "snr40" { 40.0 } else { 30.0 };
            eprintln!("{name}: SNR {snr:.1} dB at offset {at}, {} frames vs {frames}", got.len() / ch as usize);
            assert!(snr >= need, "{name}: SNR {snr}");
            assert!(((got.len() / ch as usize) as i64 - frames).abs() <= 2400, "{name}: length");
        }
        n += 1;
    }
    assert_eq!(n, 15, "every reference");
}

#[test]
fn decode_seek_lands_on_the_frame() {
    for name in ["s16.wav", "s16.flac", "st44.ogg", "st44.mp3"] {
        let path = format!("{}{name}", refs());
        let mut d = decode::open_decoder(decode::open_source(&path).unwrap()).unwrap();
        let (all, _, ch) = decode_all(&path).unwrap();
        let ch = ch as usize;
        let at = 30000usize;
        assert!(d.seek(at as u64), "{name}");
        let mut buf = vec![0.0f32; 256 * ch];
        assert_eq!(d.read(&mut buf, 256), 256, "{name}");
        let worst = (0..256 * ch).map(|i| (buf[i] - all[at * ch + i]).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-4, "{name}: after a seek, off by {worst}");
    }
}

#[test]
fn decode_sources_and_errors() {
    assert!(decode::open_source("").is_err());
    let e = decode::open_source("no/such/file.wav").err().unwrap();
    assert!(e.contains("no asset or file"), "{e}");
    let e = decode::open_decoder(decode::memory_reader(vec![7u8; 64])).err().unwrap();
    assert!(e.contains("not a sound file"), "{e}");
    assert_eq!(decode::formats(), "wav mp3 ogg opus flac");
}

/// Review 2026-11-01b: a crafted Vorbis comment header is refused (DIL's patched
/// stb_vorbis, the same file here).
#[test]
fn decode_a_crafted_ogg_comment_header_is_refused() {
    let good = std::fs::read(format!("{}st44.ogg", refs())).unwrap();
    let at = (0..good.len() - 7).find(|&i| good[i] == 3 && &good[i + 1..i + 7] == b"vorbis").unwrap();
    let vendor = at + 7;
    let vlen = u32::from_le_bytes(good[vendor..vendor + 4].try_into().unwrap()) as usize;
    let count = vendor + 4 + vlen;
    let put32 = |d: &mut Vec<u8>, i: usize, v: u32| d[i..i + 4].copy_from_slice(&v.to_le_bytes());
    for (comments, first_len, what) in [(1000u32, 0x7FFF_FFFFu32, "a comment of 2 GB"), (0x2000_0001, 4, "a list whose size overflows an int"), (0xFFFF_FFFF, 4, "a negative count"), (1, 0xFFFF_FFFF, "a negative length")] {
        let mut bad = good.clone();
        put32(&mut bad, count, comments);
        put32(&mut bad, count + 4, first_len);
        let r = decode::open_decoder(decode::memory_reader(bad));
        assert!(r.is_err(), "{what}: opened");
    }
    let mut bad = good.clone();
    put32(&mut bad, vendor, 0x7FFF_FFF0);
    assert!(decode::open_decoder(decode::memory_reader(bad)).is_err());
    assert!(decode::open_decoder(decode::memory_reader(good)).is_ok());
}

/// Review 2026-11-03c: a rate past what any device plays is refused at open.
#[test]
fn decode_an_absurd_sample_rate_is_refused() {
    let wav = |rate: u32| {
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36u32 + 64).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        for v in [1u16, 8] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&rate.wrapping_mul(16).to_le_bytes());
        for v in [16u16, 16] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(b"data");
        b.extend_from_slice(&64u32.to_le_bytes());
        b.resize(b.len() + 64, 0);
        b
    };
    assert!(decode::open_decoder(decode::memory_reader(wav(48000))).is_ok());
    let e = decode::open_decoder(decode::memory_reader(wav(0x7FFF_FFFF))).err().unwrap();
    assert!(e.contains("sample rate"), "{e}");
    let mut ogg = std::fs::read(format!("{}st44.ogg", refs())).unwrap();
    let at = (0..ogg.len() - 7).find(|&i| ogg[i] == 1 && &ogg[i + 1..i + 7] == b"vorbis").unwrap();
    ogg[at + 12..at + 16].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    let e = decode::open_decoder(decode::memory_reader(ogg)).err().unwrap();
    assert!(e.contains("sample rate"), "{e}");
}

// ---- the resampler ----

fn resample(src: &mut dyn Voice, rs: &mut dsp::Resampler, out: &mut [f32]) -> usize {
    let frames = out.len();
    let mut pull = |o: &mut [f32], n: usize| src.pull(o, n);
    rs.process(out, frames, &mut pull)
}

#[test]
fn resample_sine_keeps_pitch_and_level() {
    for (inr, outr, freq) in [(44100, 48000, 1000.0), (48000, 44100, 1000.0), (22050, 48000, 3000.0), (96000, 48000, 15000.0), (48000, 8000, 1000.0), (44100, 48000, 15000.0)] {
        let mut src = SineVoice { rate: inr, freq, left: inr as usize * 2, t: 0 };
        let mut rs = dsp::Resampler::default();
        rs.setup(inr, outr, 1);
        let mut out = vec![0.0f32; outr as usize * 2 + 64];
        let got = resample(&mut src, &mut rs, &mut out);
        assert!((got as i64 - i64::from(outr) * 2).abs() <= 1, "{inr}->{outr}: made {got}");
        let (skip, n) = (200, outr as usize);
        let at = tone_level(&out[skip..], n, 1, freq, outr);
        let off = tone_level(&out[skip..], n, 1, freq * 1.03, outr);
        assert!((at - 1.0).abs() < 0.02, "{inr}->{outr}: level {at}");
        assert!(off < 0.02, "{inr}->{outr}: leak 3% off pitch {off}");
    }
}

#[test]
fn resample_downsampling_does_not_alias() {
    let mut src = SineVoice { rate: 48000, freq: 20000.0, left: 48000, t: 0 };
    let mut rs = dsp::Resampler::default();
    rs.setup(48000, 8000, 1);
    let mut out = vec![0.0f32; 8000];
    resample(&mut src, &mut rs, &mut out);
    let folded = tone_level(&out[100..], 7000, 1, 4000.0, 8000);
    assert!(folded < 0.01, "aliased level {folded}");
}

// ---- the mixer, offline ----

#[test]
fn mixer_voices_sum_with_gain_and_end_once() {
    let mut rig = Rig::new();
    rig.offline(48000, 2);
    let (ea, fa) = counter();
    let (eb, fb) = counter();
    let a = mixer::play(Box::new(ConstVoice { rate: 48000, ch: 2, v: 0.25, left: 1000 }), 1.0, Some(Box::new(fa)));
    let b = mixer::play(Box::new(ConstVoice { rate: 48000, ch: 1, v: 0.5, left: 3000 }), 0.5, Some(Box::new(fb)));
    assert!(a != 0 && b != 0 && a != b);
    let mut buf = vec![0.0f32; 512 * 2];
    mixer::render_offline(&mut buf, 512);
    assert!((buf[0] - 0.5).abs() < 1e-6 && (buf[1] - 0.5).abs() < 1e-6, "{} {}", buf[0], buf[1]);
    for _ in 0..10 {
        mixer::render_offline(&mut buf, 512);
    }
    rig.frame();
    assert_eq!((ea.get(), eb.get()), (1, 1));
    assert!(!mixer::active(a) && !mixer::active(b));
    assert!(buf[0].abs() < 1e-6);
}

#[test]
fn mixer_pause_holds_position_and_stop_fades() {
    let mut rig = Rig::new();
    rig.offline(48000, 2);
    let (ended, f) = counter();
    let id = mixer::play(Box::new(SineVoice { rate: 48000, freq: 440.0, left: 480000, t: 0 }), 1.0, Some(Box::new(f)));
    let mut buf = vec![0.0f32; 512 * 2];
    mixer::render_offline(&mut buf, 512);
    mixer::set_paused(id, true);
    // fades out, then silent with nothing pulled
    mixer::render_offline(&mut buf, 512);
    mixer::render_offline(&mut buf, 512);
    assert!(buf.iter().fold(0.0f32, |p, s| p.max(s.abs())) < 1e-6);
    mixer::set_paused(id, false);
    mixer::render_offline(&mut buf, 512);
    assert!(buf.iter().fold(0.0f32, |p, s| p.max(s.abs())) > 0.5);
    mixer::stop(id);
    mixer::render_offline(&mut buf, 512);
    // the stop ramps down within the block rather than cutting
    assert!(buf[511 * 2].abs() < 1e-3);
    rig.frame();
    assert_eq!(ended.get(), 1);
}

#[test]
fn mixer_master_gain_and_clamp() {
    let mut rig = Rig::new();
    rig.offline(48000, 1);
    mixer::set_master_gain(2.0);
    mixer::play(Box::new(ConstVoice { rate: 48000, ch: 1, v: 0.75, left: 512 }), 1.0, None);
    let mut buf = vec![0.0f32; 512];
    mixer::render_offline(&mut buf, 512);
    // 1.5 clamped
    assert!((buf[10] - 1.0).abs() < 1e-6);
    mixer::set_master_gain(1.0);
    mixer::render_offline(&mut buf, 512);
    rig.frame();
}

#[test]
fn mixer_a_voice_at_gain_zero_ends() {
    let mut rig = Rig::new();
    rig.offline(48000, 1);
    let (ended, f) = counter();
    let id = mixer::play(Box::new(ConstVoice { rate: 48000, ch: 1, v: 0.5, left: 4800 }), 0.0, Some(Box::new(f)));
    assert!(id != 0);
    let mut buf = vec![0.0f32; 512];
    for _ in 0..12 {
        mixer::render_offline(&mut buf, 512);
    }
    rig.frame();
    assert_eq!(ended.get(), 1);
    assert!(!mixer::active(id));
}

// ---- Player, offline ----

#[test]
fn player_plays_a_wav_through_and_finishes_once() {
    let mut rig = Rig::new();
    rig.offline(44100, 2);
    let p = Player::new();
    let (finished, f) = counter();
    let (loaded, l) = counter();
    p.on_finished(f);
    p.on_loaded(l);
    p.open(&format!("{}s16.wav", refs()));
    assert!(rig.until(2000, || loaded.get() == 1));
    assert_eq!(p.duration_ms(), 2000);
    p.play();
    assert_eq!(p.state(), PlayerState::Playing);
    let mut out = Vec::new();
    rig.render(&mut out, 44100 * 3, 2, || finished.get() > 0);
    assert_eq!(finished.get(), 1);
    assert_eq!(p.state(), PlayerState::Stopped);
    assert_eq!(p.position_ms(), 0);
    let want = read_f32(&format!("{}s16.wav.f32", refs()));
    let (snr, at) = best_snr(&out, &want, 2, 1100);
    assert!(snr > 80.0, "SNR {snr} at {at}");
}

#[test]
fn player_position_seek_and_pause() {
    let mut rig = Rig::new();
    rig.offline(48000, 1);
    let p = Player::new();
    let (loaded, l) = counter();
    p.on_loaded(l);
    p.open(&format!("{}mono16.wav", refs()));
    assert!(rig.until(2000, || loaded.get() == 1));
    p.play();
    let mut out = Vec::new();
    rig.render(&mut out, 24000, 1, || false);
    let pos = p.position_ms();
    assert!((480..=530).contains(&pos), "position {pos}");
    p.seek_ms(1000);
    assert_eq!(p.position_ms(), 1000);
    out.clear();
    rig.render(&mut out, 512, 1, || false);
    std::thread::sleep(Duration::from_millis(300));
    out.clear();
    rig.render(&mut out, 4800, 1, || false);
    let pos = p.position_ms();
    assert!((1000..=1120).contains(&pos), "after seek {pos}");
    let want = read_f32(&format!("{}mono16.wav.f32", refs()));
    let (snr, _) = best_snr(&out, &want[48000..52000], 1, 1200);
    assert!(snr > 60.0, "after seek SNR {snr}");
    p.pause();
    out.clear();
    rig.render(&mut out, 512, 1, || false);
    let held = p.position_ms();
    out.clear();
    rig.render(&mut out, 4800, 1, || false);
    assert_eq!(p.position_ms(), held);
    p.stop();
    rig.frame();
    assert_eq!(p.position_ms(), 0);
}

/// Review 2026-11-10: a far seek is the end, not the start.
#[test]
fn player_a_seek_far_past_the_end_is_the_end() {
    let mut rig = Rig::new();
    rig.offline(48000, 1);
    let p = Player::new();
    let (loaded, l) = counter();
    p.on_loaded(l);
    p.open(&format!("{}mono16.wav", refs()));
    assert!(rig.until(2000, || loaded.get() == 1));
    assert!(p.duration_ms() > 0);
    p.seek_ms(1 << 62);
    assert_eq!(p.position_ms(), p.duration_ms());
    p.seek_ms(i64::MAX);
    assert_eq!(p.position_ms(), p.duration_ms());
}

#[test]
fn player_loops_play_n_times_then_finish() {
    let mut rig = Rig::new();
    rig.offline(48000, 1);
    let p = Player::new();
    let (finished, f) = counter();
    let (loaded, l) = counter();
    p.on_finished(f);
    p.on_loaded(l);
    p.set_loops(3);
    p.open(&write_tone_wav("short.wav", 48000, 1, 0.1, 440.0, 0.5));
    assert!(rig.until(2000, || loaded.get() == 1));
    p.play();
    let mut out = Vec::new();
    rig.render(&mut out, 48000, 1, || finished.get() > 0);
    assert_eq!(finished.get(), 1);
    let last = out.iter().rposition(|v| v.abs() > 1e-4).unwrap_or(0) as i64;
    assert!((last - 3 * 4800).abs() < 600, "last sound at {last}");
}

/// Review 2026-11-02i: an empty file looping for ever plays nothing and finishes once.
#[test]
fn player_an_empty_file_looping_forever_finishes() {
    let mut rig = Rig::new();
    rig.offline(48000, 1);
    let path = scratch("empty-loop.wav");
    assert!(rdil_wav::write_wav_file(&path, &[], 0, 1, 48000, rdil_wav::Format::Pcm16));
    let p = Player::new();
    let (finished, f) = counter();
    let (loaded, l) = counter();
    p.on_finished(f);
    p.on_loaded(l);
    p.set_loops(-1);
    p.open(&path);
    assert!(rig.until(2000, || loaded.get() == 1));
    p.play();
    let mut out = Vec::new();
    rig.render(&mut out, 48000, 1, || finished.get() > 0);
    assert_eq!(finished.get(), 1);
    assert_eq!(p.state(), PlayerState::Stopped);
}

/// Review 2026-11-01b: muted, it plays on in silence (and finishes).
#[test]
fn player_a_muted_player_keeps_time_and_finishes() {
    let mut rig = Rig::new();
    rig.offline(48000, 1);
    let p = Player::new();
    let (finished, f) = counter();
    let (loaded, l) = counter();
    p.on_finished(f);
    p.on_loaded(l);
    p.open(&write_tone_wav("muted.wav", 48000, 1, 0.5, 440.0, 0.5));
    assert!(rig.until(2000, || loaded.get() == 1));
    p.set_muted(true);
    p.play();
    let mut out = Vec::new();
    rig.render(&mut out, 12000, 1, || false);
    let pos = p.position_ms();
    assert!((200..=300).contains(&pos), "position after 250 ms muted: {pos}");
    assert_eq!(out.iter().fold(0.0f32, |p, v| p.max(v.abs())), 0.0);
    p.seek_ms(100);
    out.clear();
    rig.render(&mut out, 4800, 1, || false);
    let pos = p.position_ms();
    assert!((100..=220).contains(&pos), "after a seek {pos}");
    rig.render(&mut out, 96000, 1, || finished.get() > 0);
    assert_eq!(finished.get(), 1);
}

/// Review 2026-11-01b: six channels stay in their channels past the ring's wrap.
#[test]
fn player_six_channels_stay_in_their_channels() {
    let mut rig = Rig::new();
    rig.offline(48000, 2);
    let (rate, ch, n) = (48000usize, 6usize, 48000 * 3);
    let mut bytes = Vec::with_capacity(n * ch * 2);
    for _ in 0..n {
        for c in 0..ch {
            let v: i16 = match c {
                0 => 16000,
                1 => -8000,
                _ => 1000 * c as i16,
            };
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    let path = scratch("six.wav");
    assert!(rdil_wav::write_wav_file(&path, &bytes, n, ch, rate as u32, rdil_wav::Format::Pcm16));
    let p = Player::new();
    let (finished, f) = counter();
    let (loaded, l) = counter();
    p.on_finished(f);
    p.on_loaded(l);
    p.open(&path);
    assert!(rig.until(2000, || loaded.get() == 1));
    p.play();
    let mut out = Vec::new();
    rig.render(&mut out, rate * 4, 2, || finished.get() > 0);
    assert_eq!(finished.get(), 1);
    let (l, r) = (16000.0 / 32768.0f32, -8000.0 / 32768.0f32);
    let (mut bad, mut heard) = (0, 0);
    for fr in out.chunks_exact(2) {
        if fr[0] == 0.0 && fr[1] == 0.0 {
            continue;
        }
        heard += 1;
        if (fr[0] - l).abs() > 1e-3 || (fr[1] - r).abs() > 1e-3 {
            bad += 1;
        }
    }
    assert!(heard > n - 2048, "frames heard {heard}");
    assert_eq!(bad, 0, "frames in the wrong channels");
}

#[test]
fn player_two_players_at_once_and_a_resampled_one() {
    let mut rig = Rig::new();
    rig.offline(48000, 2);
    let a = write_tone_wav("a440.wav", 48000, 1, 0.5, 440.0, 0.4);
    let b = write_tone_wav("b1000.wav", 44100, 2, 0.5, 1000.0, 0.4);
    let (pa, pb) = (Player::new(), Player::new());
    let (loaded, finished) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    for p in [&pa, &pb] {
        let (l, f) = (loaded.clone(), finished.clone());
        p.on_loaded(move || l.set(l.get() + 1));
        p.on_finished(move || f.set(f.get() + 1));
    }
    pa.open(&a);
    pb.open(&b);
    assert!(rig.until(2000, || loaded.get() == 2));
    pa.play();
    pb.play();
    let mut out = Vec::new();
    rig.render(&mut out, 48000, 2, || finished.get() == 2);
    assert_eq!(finished.get(), 2);
    let l440 = tone_level(&out[2 * 2000..], 12000, 2, 440.0, 48000);
    let l1000 = tone_level(&out[2 * 2000..], 12000, 2, 1000.0, 48000);
    assert!((l440 - 0.4).abs() < 0.02, "440 Hz at {l440}");
    assert!((l1000 - 0.4).abs() < 0.02, "1 kHz (a 44.1 kHz file) at {l1000}");
}

#[test]
fn player_a_bad_source_says_so() {
    let mut rig = Rig::new();
    rig.offline(48000, 2);
    let p = Player::new();
    let err = Rc::new(RefCell::new(String::new()));
    let e2 = err.clone();
    p.on_error(move |e| *e2.borrow_mut() = e.to_string());
    p.open("nothing/here.wav");
    p.play();
    assert!(rig.until(2000, || !err.borrow().is_empty()));
    assert_eq!(p.status(), PlayerStatus::Invalid);
    assert_eq!(p.state(), PlayerState::Stopped);
}

/// Review 2026-11-04g: a failed load, or a new source, lets the focus go.
#[test]
fn player_a_failed_load_or_a_new_source_lets_the_focus_go() {
    let mut rig = Rig::new();
    rig.offline(48000, 2);
    let before = rdil_audio::focus_held();
    {
        let p = Player::new();
        let failed = Rc::new(Cell::new(false));
        let f2 = failed.clone();
        p.on_error(move |_| f2.set(true));
        p.open("nothing/here.wav");
        p.play();
        assert_eq!(rdil_audio::focus_held(), before + 1);
        assert!(rig.until(2000, || failed.get()));
        assert_eq!(rdil_audio::focus_held(), before);
    }
    {
        let path = write_tone_wav("focus.wav", 48000, 2, 0.5, 440.0, 0.2);
        let p = Player::new();
        p.open(&path);
        p.play();
        assert!(rig.until(2000, || p.state() == PlayerState::Playing));
        assert_eq!(rdil_audio::focus_held(), before + 1);
        // a new source: Stopped, as stop() would leave it
        p.open(&path);
        assert_eq!(p.state(), PlayerState::Stopped);
        assert_eq!(rdil_audio::focus_held(), before);
    }
    assert_eq!(rdil_audio::focus_held(), before);
}

/// Review 2026-11-04b: a handler that replaces itself survives.
#[test]
fn player_a_loaded_handler_replacing_itself_survives() {
    let mut rig = Rig::new();
    rig.offline(44100, 2);
    let p = Rc::new(Player::new());
    let alive = Rc::new(Cell::new(false));
    let (p2, a2) = (Rc::downgrade(&p), alive.clone());
    p.on_loaded(move || {
        if let Some(p) = p2.upgrade() {
            p.on_loaded(|| {});
        }
        a2.set(true);
    });
    p.open(&format!("{}s16.wav", refs()));
    assert!(rig.until(2000, || alive.get()));
}

// ---- Clip, offline ----

#[test]
fn clip_overlapping_plays() {
    let mut rig = Rig::new();
    rig.offline(48000, 1);
    let path = write_tone_wav("click.wav", 48000, 1, 0.05, 2000.0, 0.3);
    let c = Clip::new();
    let (stopped, f) = counter();
    c.on_stopped(f);
    c.load(&path);
    // a play before it is ready plays once it is
    c.play(1.0, 1);
    assert!(rig.until(2000, || c.status() == ClipStatus::Ready && c.playing()));
    c.play(1.0, 1);
    let mut buf = vec![0.0f32; 512];
    mixer::render_offline(&mut buf, 512);
    let peak = buf.iter().fold(0.0f32, |p, s| p.max(s.abs()));
    assert!(peak > 0.5, "peak {peak}");
    for _ in 0..10 {
        mixer::render_offline(&mut buf, 512);
    }
    rig.frame();
    assert!(!c.playing());
    assert_eq!(stopped.get(), 1);
    assert_eq!(c.duration_ms(), 50);
}

/// Review 2026-11-04g: a new source ends the voices playing (and on_stopped comes).
#[test]
fn clip_a_new_source_ends_the_voices_playing() {
    let mut rig = Rig::new();
    rig.offline(48000, 1);
    let a = write_tone_wav("loop_a.wav", 48000, 1, 0.05, 500.0, 0.3);
    let b = write_tone_wav("loop_b.wav", 48000, 1, 0.05, 900.0, 0.3);
    let c = Clip::new();
    let (stopped, f) = counter();
    c.on_stopped(f);
    c.load(&a);
    assert!(rig.until(2000, || c.status() == ClipStatus::Ready));
    c.play(1.0, -1);
    assert!(c.playing());
    let mut buf = vec![0.0f32; 512];
    mixer::render_offline(&mut buf, 512);
    c.load(&b);
    for _ in 0..10 {
        mixer::render_offline(&mut buf, 512);
    }
    rig.frame();
    assert!(!c.playing());
    assert_eq!(stopped.get(), 1);
}

/// Review 2026-11-04b: a status handler replacing itself, or dropping its clip, survives.
#[test]
fn clip_a_status_handler_replacing_itself_or_its_clip_survives() {
    let mut rig = Rig::new();
    rig.offline(48000, 1);
    let path = write_tone_wav("self.wav", 48000, 1, 0.05, 1000.0, 0.3);
    {
        let c = Rc::new(Clip::new());
        let (alive, second) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
        let (c2, a2, s2) = (Rc::downgrade(&c), alive.clone(), second.clone());
        c.on_status(move || {
            let Some(c) = c2.upgrade() else { return };
            if c.status() != ClipStatus::Ready {
                return;
            }
            let s3 = s2.clone();
            c.on_status(move || s3.set(s3.get() + 1));
            a2.set(true);
        });
        c.load(&path);
        assert!(rig.until(2000, || c.status() == ClipStatus::Ready));
        rig.frame();
        assert!(alive.get());
    }
    {
        // a pending play, and a handler that drops the Clip once it is ready
        let holder: Rc<RefCell<Option<Clip>>> = Rc::new(RefCell::new(Some(Clip::new())));
        let hit = Rc::new(Cell::new(false));
        let (h2, hit2) = (holder.clone(), hit.clone());
        holder.borrow().as_ref().unwrap().on_status(move || {
            let ready = h2.try_borrow().ok().and_then(|c| c.as_ref().map(|c| c.status() == ClipStatus::Ready)).unwrap_or(false);
            if ready {
                hit2.set(true);
                // dropped once this handler is done with it
                let h3 = h2.clone();
                std::mem::drop(h3);
            }
        });
        holder.borrow().as_ref().unwrap().load(&path);
        holder.borrow().as_ref().unwrap().play(1.0, 1);
        assert!(rig.until(2000, || hit.get()));
        *holder.borrow_mut() = None;
        rig.frame();
    }
}

/// Review 2026-11-03c: a FLAC that says it is 2^36 frames loads as the 2 s it is.
#[test]
fn clip_a_header_length_past_the_file_loads_what_is_there() {
    let mut rig = Rig::new();
    rig.offline(48000, 2);
    let mut b = std::fs::read(format!("{}s16.flac", refs())).unwrap();
    assert!(b.len() > 42 && &b[..4] == b"fLaC");
    b[21] |= 0x0F;
    for x in &mut b[22..=25] {
        *x = 0xFF;
    }
    let path = scratch("huge-length.flac");
    std::fs::write(&path, &b).unwrap();
    let c = Clip::new();
    c.load(&path);
    assert!(rig.until(5000, || c.status() != ClipStatus::Loading));
    assert_eq!(c.status(), ClipStatus::Ready, "{}", c.error());
    assert_eq!(c.duration_ms(), 2000);
}

/// Review 2026-11-09d: a file that will not open says so.
#[test]
fn clip_a_file_that_will_not_open_says_so() {
    let mut rig = Rig::new();
    rig.offline(48000, 2);
    let c = Clip::new();
    c.load("/no/such/dil-folder/gone.wav");
    assert!(rig.until(5000, || c.status() != ClipStatus::Loading));
    assert_eq!(c.status(), ClipStatus::Error);
    assert!(c.error().contains("cannot open"), "{}", c.error());
}

// ---- the codecs (DIL's media-audio-codecs, as far as round trips) ----

#[test]
fn codecs_opus_and_mp3_round_trip() {
    let rate = 48000;
    let n = rate as usize;
    let pcm: Vec<f32> = (0..n).map(|i| 0.4 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin()).collect();
    let ogg = rdil_audio::codec::encode_opus(&pcm, n, rate, 1, &rdil_audio::codec::OpusOptions::default()).unwrap();
    let (back, r, ch) = rdil_audio::codec::decode_all(decode::memory_reader(ogg)).unwrap();
    assert_eq!((r, ch), (48000, 1));
    assert!(((back.len() as i64) - n as i64).abs() < 960, "opus length {}", back.len());
    let lvl = tone_level(&back[4800..], 24000, 1, 440.0, 48000);
    assert!((lvl - 0.4).abs() < 0.05, "opus 440 Hz at {lvl}");
    let mp3 = rdil_audio::codec::encode_mp3(&pcm, n, rate, 1, &rdil_audio::codec::Mp3Options::default()).unwrap();
    let (back, r, _) = rdil_audio::codec::decode_all(decode::memory_reader(mp3)).unwrap();
    assert_eq!(r, 16000);
    let lvl = tone_level(&back[1600..], 8000, 1, 440.0, 16000);
    assert!((lvl - 0.4).abs() < 0.05, "mp3 440 Hz at {lvl}");
}

// ---- the device (WASAPI) ----

#[test]
fn device_a_silent_low_latency_stream_runs() {
    let _rig = Rig::new();
    if !rdil_audio::can_play() {
        return;
    }
    let o = StreamOptions { latency: Latency::Low, ..Default::default() };
    let out = Out::open(&o, Box::new(|f: &mut [f32], frames, ch| f[..frames * ch].fill(0.0)));
    assert!(out.valid(), "{}", out.error());
    let g = out.granted();
    eprintln!("low latency: {} Hz, buffer {} frames, {:.1} ms", g.sample_rate, g.buffer_frames, g.latency_ms);
    std::thread::sleep(Duration::from_millis(500));
    assert!(out.frames() > 0);
    let g2 = Out::open(&StreamOptions::default(), Box::new(|f: &mut [f32], frames, ch| f[..frames * ch].fill(0.0)));
    assert!(g2.valid());
    std::thread::sleep(Duration::from_millis(1500));
    eprintln!("normal: frames {}, underruns {}", g2.frames(), g2.underruns());
    assert!(g2.frames() as f64 > f64::from(g2.granted().sample_rate) * 1.2);
    assert_eq!(g2.underruns(), 0);
}

fn audible() -> bool {
    std::env::var_os("RDIL_AUDIO_AUDIBLE").is_some()
}

#[test]
fn device_steady_sine_has_no_underruns() {
    let _rig = Rig::new();
    if !audible() || !rdil_audio::can_play() {
        return;
    }
    let mut t = 0u64;
    let out = Out::open(
        &StreamOptions::default(),
        Box::new(move |f: &mut [f32], frames, ch| {
            let rate = rdil_audio::callback_rate();
            for i in 0..frames {
                let s = 0.1 * (2.0 * std::f64::consts::PI * 440.0 * t as f64 / f64::from(rate)).sin() as f32;
                t += 1;
                f[i * ch..i * ch + ch].fill(s);
            }
        }),
    );
    assert!(out.valid(), "{}", out.error());
    std::thread::sleep(Duration::from_millis(2000));
    assert!(out.frames() as f64 > f64::from(out.granted().sample_rate) * 1.8);
    assert_eq!(out.underruns(), 0);
}

#[test]
fn device_two_wavs_overlapped_through_the_mixer() {
    let mut rig = Rig::new();
    if !audible() || !rdil_audio::can_play() {
        return;
    }
    mixer::use_device();
    let a = write_tone_wav("dev_a.wav", 44100, 1, 1.0, 523.25, 0.15);
    let b = write_tone_wav("dev_b.wav", 48000, 2, 1.0, 659.25, 0.15);
    let (pa, pb) = (Player::new(), Player::new());
    let (loaded, finished) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    for p in [&pa, &pb] {
        let (l, f) = (loaded.clone(), finished.clone());
        p.on_loaded(move || l.set(l.get() + 1));
        p.on_finished(move || f.set(f.get() + 1));
    }
    pa.open(&a);
    pb.open(&b);
    assert!(rig.until(2000, || loaded.get() == 2));
    pa.play();
    std::thread::sleep(Duration::from_millis(300));
    pb.play();
    assert!(rig.until(3000, || finished.get() == 2), "{}", mixer::error());
    assert_eq!(mixer::underruns(), 0);
}

/// A sine played is heard back through the microphone: only where the default output loops
/// into the default input (a virtual device such as BlackHole), RDIL_AUDIO_LOOPBACK=1.
#[test]
fn device_a_sine_played_comes_back_through_the_microphone() {
    let _rig = Rig::new();
    if std::env::var_os("RDIL_AUDIO_LOOPBACK").is_none() || !rdil_audio::can_play() {
        return;
    }
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::<f32>::new()));
    let h = heard.clone();
    let mic = rdil_audio::In::open(&StreamOptions { channels: 1, ..Default::default() }, Box::new(move |f: &[f32], frames, ch| {
        let mut v = h.lock().unwrap();
        v.extend((0..frames).map(|i| f[i * ch]));
    }));
    assert!(mic.valid(), "{}", mic.error());
    let rate = mic.granted().sample_rate;
    let mut t = 0u64;
    let out = Out::open(
        &StreamOptions::default(),
        Box::new(move |f: &mut [f32], frames, ch| {
            let r = rdil_audio::callback_rate();
            for i in 0..frames {
                let s = 0.4 * (2.0 * std::f64::consts::PI * 440.0 * t as f64 / f64::from(r)).sin() as f32;
                t += 1;
                f[i * ch..i * ch + ch].fill(s);
            }
        }),
    );
    assert!(out.valid(), "{}", out.error());
    std::thread::sleep(Duration::from_millis(1500));
    drop(out);
    let v = heard.lock().unwrap().clone();
    eprintln!("heard {} frames at {rate} Hz, {} overruns", v.len(), mic.overruns());
    assert!(v.len() as f64 > f64::from(rate) * 1.0, "heard only {} frames", v.len());
    let tail = &v[v.len() / 2..];
    let lvl = tone_level(tail, tail.len(), 1, 440.0, rate);
    assert!((lvl - 0.4).abs() < 0.08, "440 Hz came back at {lvl}");
}

/// A WAV written to and read back from a UTF-8 path (review 2026-11-05b).
#[test]
fn wav_a_utf8_path_is_written_and_read_back() {
    let path = scratch("rec-caf\u{e9}-\u{20ac}.wav");
    let _ = std::fs::remove_file(&path);
    let mut w = rdil_wav::WavWriter::default();
    assert!(w.open(&path, 2, 8000, rdil_wav::Format::Pcm16));
    let bytes = vec![0u8; 800 * 2 * 2];
    w.write(&bytes, 800);
    w.close();
    assert!(std::path::Path::new(&path).exists());
    let info = rdil_wav::read_wav_info_file(&path);
    assert!(info.channels == 2 && info.sample_rate == 8000);
    let (pcm, _) = rdil_wav::read_wav_pcm_file(&path);
    assert_eq!(pcm.len(), 800 * 2 * 2);
    let _ = std::fs::remove_file(&path);
}
