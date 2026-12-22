//! Recording to a file (DIL's dil_audio_record.cpp): the microphone into a WAV file
//! (16-bit PCM), written on a thread of its own so the audio thread never touches the
//! disk. Needs the `record` feature.

use crate::dsp::SampleRing;
use crate::{In, StreamOptions, can_record};
use rdil_ui::Cx;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Shared {
    running: AtomicBool,
    quit: AtomicBool,
    /// frames on disk
    written: AtomicU64,
    /// a float's bits: the loudest since take_peak()
    peak_bits: AtomicU32,
    dropped: AtomicU64,
    rate: AtomicI32,
    error: Mutex<String>,
}

/// The microphone into a WAV file. Frame-thread API.
#[derive(Default)]
pub struct Recorder {
    sh: Arc<Shared>,
    input: In,
    writer: Option<std::thread::JoinHandle<()>>,
}

impl Recorder {
    pub fn new() -> Recorder {
        Recorder::default()
    }

    /// Starts recording to `path`. The microphone permission must be granted (on Android:
    /// asked for here when it is not, and the start fails saying so -- start again once
    /// it is). `done` hears whether recording started.
    pub fn start(&mut self, cx: &mut Cx, path: &str, options: &StreamOptions, done: impl FnOnce(bool, &str)) {
        self.stop();
        let fail = |sh: &Shared, done: Box<dyn FnOnce(bool, &str) + '_>, e: &str| {
            *sh.error.lock().unwrap_or_else(|p| p.into_inner()) = e.to_string();
            done(false, e);
        };
        let done: Box<dyn FnOnce(bool, &str) + '_> = Box::new(done);
        *self.sh.error.lock().unwrap_or_else(|p| p.into_inner()) = String::new();
        let perm = "android.permission.RECORD_AUDIO";
        if !rdil_ui::screen::platform::has_permission(cx, perm) {
            rdil_ui::screen::platform::request_permissions(cx, &[perm.to_string()]);
            return fail(&self.sh, done, "the microphone permission was not granted (asked for now: start again once it is)");
        }
        if !can_record() {
            return fail(&self.sh, done, "recording is not in this build (AUDIO record)");
        }
        let ring = SampleRing::new((if options.sample_rate > 0 { options.sample_rate } else { 48000 }) as usize * 2 * 2);
        let sh = self.sh.clone();
        sh.quit.store(false, Ordering::Release);
        sh.written.store(0, Ordering::Release);
        sh.dropped.store(0, Ordering::Release);
        let (r2, s2) = (ring.clone(), sh.clone());
        self.input = In::open(
            options,
            Box::new(move |input: &[f32], frames: usize, channels: usize| {
                let n = frames * channels;
                let peak = input[..n].iter().fold(0.0f32, |p, &x| p.max(x.abs()));
                let bits = peak.to_bits();
                let mut cur = s2.peak_bits.load(Ordering::Relaxed);
                while bits > cur {
                    match s2.peak_bits.compare_exchange_weak(cur, bits, Ordering::Relaxed, Ordering::Relaxed) {
                        Ok(_) => break,
                        Err(c) => cur = c,
                    }
                }
                if r2.write(&input[..n], channels) < n {
                    s2.dropped.fetch_add(1, Ordering::Relaxed);
                }
            }),
        );
        if !self.input.valid() {
            let e = self.input.error();
            return fail(&self.sh, done, &e);
        }
        let g = self.input.granted();
        sh.rate.store(g.sample_rate, Ordering::Release);
        let ch = g.channels.max(1) as usize;
        let mut wav = rdil_wav::WavWriter::default();
        if !wav.open(path, ch, g.sample_rate as u32, rdil_wav::Format::Pcm16) {
            self.input.close();
            return fail(&self.sh, done, &format!("cannot write {path}"));
        }
        sh.running.store(true, Ordering::Release);
        let w = sh.clone();
        self.writer = std::thread::Builder::new()
            .name("rdil-audio-record".into())
            .spawn(move || {
                let mut f = vec![0.0f32; 8192];
                let mut bytes = Vec::with_capacity(8192 * 2);
                loop {
                    let last = w.quit.load(Ordering::Acquire);
                    let take = f.len() - f.len() % ch;
                    let n = ring.read(&mut f[..take]);
                    if n > 0 {
                        bytes.clear();
                        for &x in &f[..n] {
                            let v = (x * 32767.0).clamp(-32768.0, 32767.0).round() as i16;
                            bytes.extend_from_slice(&v.to_le_bytes());
                        }
                        wav.write(&bytes, n / ch);
                        w.written.fetch_add((n / ch) as u64, Ordering::Relaxed);
                        continue;
                    }
                    if last {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                wav.close();
            })
            .ok();
        done(true, "");
    }

    pub fn stop(&mut self) {
        if !self.sh.running.load(Ordering::Acquire) {
            return;
        }
        // the callback is over once this returns
        self.input.close();
        self.sh.quit.store(true, Ordering::Release);
        if let Some(t) = self.writer.take() {
            let _ = t.join();
        }
        self.sh.running.store(false, Ordering::Release);
    }

    pub fn recording(&self) -> bool {
        self.sh.running.load(Ordering::Acquire)
    }

    pub fn duration_ms(&self) -> i64 {
        let rate = self.sh.rate.load(Ordering::Acquire);
        if rate > 0 { (self.sh.written.load(Ordering::Relaxed) * 1000 / rate as u64) as i64 } else { 0 }
    }

    /// The loudest sample since the last call, 0..1: what a level meter reads.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.sh.peak_bits.swap(0, Ordering::AcqRel))
    }

    pub fn error(&self) -> String {
        self.sh.error.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop();
    }
}
