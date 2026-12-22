//! The audio thread's tools (DIL's dil_audio_dsp.h): a sample ring one thread writes and
//! another reads, and the windowed-sinc resampler the mixer and the encoders use.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

/// Samples one thread writes and one reads, never blocking (the player's decode-ahead).
/// Each slot holds an f32's bits: a slot is written only while it is outside what the
/// reader may read, and read only after the writer published it (Release on `w`).
pub struct SampleRing {
    buf: Box<[AtomicU32]>,
    mask: usize,
    w: AtomicUsize,
    r: AtomicUsize,
}

impl SampleRing {
    /// A ring of at least `capacity` samples (a power of two).
    pub fn new(capacity: usize) -> Arc<SampleRing> {
        let c = capacity.max(1).next_power_of_two();
        Arc::new(SampleRing { buf: (0..c).map(|_| AtomicU32::new(0)).collect(), mask: c - 1, w: AtomicUsize::new(0), r: AtomicUsize::new(0) })
    }

    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    pub fn readable(&self) -> usize {
        self.w.load(Ordering::Acquire) - self.r.load(Ordering::Relaxed)
    }

    pub fn writable(&self) -> usize {
        self.buf.len() - (self.w.load(Ordering::Relaxed) - self.r.load(Ordering::Acquire))
    }

    /// Writes what fits (whole `frame`s of it); how many samples.
    pub fn write(&self, src: &[f32], frame: usize) -> usize {
        let w = self.w.load(Ordering::Relaxed);
        let mut room = self.buf.len() - (w - self.r.load(Ordering::Acquire));
        if frame > 1 {
            room -= room % frame;
        }
        let n = src.len().min(room);
        for (i, v) in src[..n].iter().enumerate() {
            self.buf[(w + i) & self.mask].store(v.to_bits(), Ordering::Relaxed);
        }
        self.w.store(w + n, Ordering::Release);
        n
    }

    /// Reads up to `dst.len()` samples; how many.
    pub fn read(&self, dst: &mut [f32]) -> usize {
        let r = self.r.load(Ordering::Relaxed);
        let have = self.w.load(Ordering::Acquire) - r;
        let n = dst.len().min(have);
        for (i, d) in dst[..n].iter_mut().enumerate() {
            *d = f32::from_bits(self.buf[(r + i) & self.mask].load(Ordering::Relaxed));
        }
        self.r.store(r + n, Ordering::Release);
        n
    }

    /// Everything written so far, dropped (the reader's side).
    pub fn drain(&self) {
        self.r.store(self.w.load(Ordering::Acquire), Ordering::Release);
    }

    pub fn written(&self) -> usize {
        self.w.load(Ordering::Acquire)
    }

    pub fn skip_to(&self, w: usize) {
        self.r.store(w, Ordering::Release);
    }
}

/// Windowed-sinc (Blackman) resampling, 32 taps, 128 phases linearly interpolated: what
/// plays a 44.1 kHz voice on a 48 kHz device.
#[derive(Clone, Default)]
pub struct Resampler {
    in_rate: i32,
    out_rate: i32,
    ch: usize,
    step: f64,
    pos: f64,
    /// frames in buf
    have: i32,
    ended: bool,
    /// zero frames appended after the end
    tail: i32,
    /// the input frame buf[0] is (negative: the silent history)
    origin: i64,
    /// once ended: the input frame after the last real one
    real_end: i64,
    table: Vec<f32>,
    buf: Vec<f32>,
}

pub const HALF: i32 = 16;
pub const TAPS: usize = 2 * HALF as usize;
pub const PHASES: usize = 128;
/// frames pulled at a time
pub const CHUNK: i32 = 256;

impl Resampler {
    pub fn setup(&mut self, in_rate: i32, out_rate: i32, channels: usize) {
        self.in_rate = in_rate;
        self.out_rate = out_rate;
        self.ch = channels;
        self.step = f64::from(in_rate) / f64::from(out_rate);
        let fc = 0.94 * if out_rate < in_rate { f64::from(out_rate) / f64::from(in_rate) } else { 1.0 };
        self.table = vec![0.0; (PHASES + 1) * TAPS];
        let pi = std::f64::consts::PI;
        for p in 0..=PHASES {
            let frac = p as f64 / PHASES as f64;
            let mut sum = 0.0;
            for t in 0..TAPS {
                // the distance from the output point
                let x = (t as f64 - f64::from(HALF) + 1.0) - frac;
                let s = if x.abs() > 1e-9 { (pi * fc * x).sin() / (pi * x) } else { fc };
                let w = 0.42 + 0.5 * (pi * x / f64::from(HALF)).cos() + 0.08 * (2.0 * pi * x / f64::from(HALF)).cos();
                let v = if x.abs() >= f64::from(HALF) { 0.0 } else { s * w };
                self.table[p * TAPS + t] = v as f32;
                sum += v;
            }
            if sum != 0.0 {
                for t in 0..TAPS {
                    self.table[p * TAPS + t] = (f64::from(self.table[p * TAPS + t]) / sum) as f32;
                }
            }
        }
        self.buf = vec![0.0; (CHUNK as usize + TAPS + 4) * channels];
        self.reset();
    }

    pub fn reset(&mut self) {
        self.buf.fill(0.0);
        self.have = HALF - 1;
        self.pos = f64::from(HALF - 1);
        self.ended = false;
        self.tail = 0;
        self.origin = -i64::from(HALF - 1);
        self.real_end = 0;
    }

    pub fn passthrough(&self) -> bool {
        self.in_rate == self.out_rate
    }

    /// Up to `frames` output frames pulled through `src` (frames wanted -> got; fewer is
    /// its end); how many were made.
    pub fn process(&mut self, out: &mut [f32], frames: usize, src: &mut dyn FnMut(&mut [f32], usize) -> usize) -> usize {
        let ch = self.ch;
        let mut done = 0;
        while done < frames {
            let mut base = self.pos as i32;
            while base + HALF >= self.have {
                if !self.fill(src) {
                    // the source and its tail are spent
                    return done;
                }
                base = self.pos as i32;
            }
            if self.ended && self.origin as f64 + self.pos >= self.real_end as f64 {
                return done;
            }
            let frac = self.pos - f64::from(base);
            let pf = frac * PHASES as f64;
            let p = pf as usize;
            let mix = (pf - p as f64) as f32;
            let row0 = &self.table[p * TAPS..p * TAPS + TAPS];
            let row1 = &self.table[(p + 1) * TAPS..(p + 1) * TAPS + TAPS];
            let first = (base - HALF + 1) as usize;
            for c in 0..ch {
                let mut acc = 0.0f32;
                for t in 0..TAPS {
                    let k = row0[t] + (row1[t] - row0[t]) * mix;
                    acc += self.buf[(first + t) * ch + c] * k;
                }
                out[done * ch + c] = acc;
            }
            done += 1;
            self.pos += self.step;
        }
        done
    }

    fn fill(&mut self, src: &mut dyn FnMut(&mut [f32], usize) -> usize) -> bool {
        let ch = self.ch;
        let drop = ((self.pos as i32) - (HALF - 1)).min(self.have);
        if drop > 0 {
            let d = drop as usize * ch;
            self.buf.copy_within(d..self.have as usize * ch, 0);
            self.have -= drop;
            self.pos -= f64::from(drop);
            self.origin += i64::from(drop);
        }
        let room = (self.buf.len() / ch) as i32 - self.have;
        if room <= 0 {
            return false;
        }
        let want = room.min(CHUNK);
        let at = self.have as usize * ch;
        let mut got = 0;
        if !self.ended {
            got = src(&mut self.buf[at..at + want as usize * ch], want as usize) as i32;
            if got < want {
                self.ended = true;
                self.real_end = self.origin + i64::from(self.have) + i64::from(got);
            }
        }
        if self.ended && got < want {
            let pad = (want - got).min(HALF + 1 - self.tail);
            if pad > 0 {
                let from = at + got as usize * ch;
                self.buf[from..from + pad as usize * ch].fill(0.0);
                self.tail += pad;
                got += pad;
            }
        }
        self.have += got;
        got > 0
    }
}
