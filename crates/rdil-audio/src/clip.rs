//! Clip: a short sound, decoded whole, played as often as asked (DIL's
//! dil_audio_clip.cpp): what SoundEffect is. The PCM is decoded once, off the frame
//! thread, and kept; each play() is a new voice, so presses in quick succession overlap
//! rather than restart.

use crate::decode::{open_decoder, open_source};
use crate::mixer::{self, Voice, VoiceId};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipStatus {
    Null,
    Loading,
    Ready,
    Error,
}

const LOADING: i32 = 1;
const READY: i32 = 2;
const ERROR: i32 = 3;

#[derive(Default)]
struct Pcm {
    status: AtomicI32,
    /// written by the loader before status moves on; read-only once Ready
    body: Mutex<(String, i32, i32, Arc<Vec<f32>>)>,
}

impl Pcm {
    fn body(&self) -> std::sync::MutexGuard<'_, (String, i32, i32, Arc<Vec<f32>>)> {
        self.body.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct ClipVoice {
    samples: Arc<Vec<f32>>,
    rate: i32,
    ch: usize,
    loops: i32,
    at: usize,
}

impl Voice for ClipVoice {
    fn sample_rate(&self) -> i32 {
        self.rate
    }
    fn channels(&self) -> i32 {
        self.ch as i32
    }
    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        let total = self.samples.len() / self.ch;
        let mut done = 0;
        while done < frames && total > 0 {
            if self.at >= total {
                if self.loops == 1 {
                    break;
                }
                if self.loops > 1 {
                    self.loops -= 1;
                }
                self.at = 0;
            }
            let n = (total - self.at).min(frames - done);
            out[done * self.ch..(done + n) * self.ch].copy_from_slice(&self.samples[self.at * self.ch..(self.at + n) * self.ch]);
            self.at += n;
            done += n;
        }
        done
    }
}

/// 2^26 samples: what a sound held whole may be.
const MAX_SAMPLES: usize = 1 << 26;

fn load_worker(pcm: Arc<Pcm>, source: String) {
    let mut err = String::new();
    match open_source(&source).and_then(open_decoder) {
        Err(e) => err = e,
        Ok(mut dec) => {
            let ch = dec.channels() as usize;
            let want = dec.length() as usize * ch;
            let mut all = Vec::with_capacity(want.min(1 << 24));
            let mut buf = vec![0.0f32; 4096 * ch];
            let mut too_long = false;
            loop {
                let got = dec.read(&mut buf, 4096);
                if got == 0 {
                    break;
                }
                if all.len() + got * ch > MAX_SAMPLES {
                    // the header said less than the stream holds
                    too_long = true;
                    break;
                }
                all.extend_from_slice(&buf[..got * ch]);
            }
            if too_long {
                err = "the sound is too long to hold in memory".into();
            } else if all.is_empty() {
                err = "the sound is empty".into();
            } else {
                let mut b = pcm.body();
                b.1 = dec.sample_rate();
                b.2 = ch as i32;
                b.3 = Arc::new(all);
            }
        }
    }
    let ok = !pcm.body().3.is_empty();
    if ok {
        pcm.status.store(READY, Ordering::Release);
    } else {
        pcm.body().0 = if err.is_empty() { format!("could not decode {source}") } else { err };
        pcm.status.store(ERROR, Ordering::Release);
    }
    crate::post(move |_cx| loaded(&pcm));
}

type Cb = Option<Box<dyn FnMut()>>;

struct Inner {
    pcm: Option<Arc<Pcm>>,
    source: String,
    voices: Vec<VoiceId>,
    pending_loops: i32,
    pending_gain: f32,
    pending: bool,
    on_status: Cb,
    on_stopped: Cb,
    on_started: Cb,
}

thread_local! {
    static OWNERS: RefCell<Vec<(usize, Weak<RefCell<Inner>>)>> = const { RefCell::new(Vec::new()) };
}

fn key(p: &Arc<Pcm>) -> usize {
    Arc::as_ptr(p) as usize
}

fn fire(c: &Rc<RefCell<Inner>>, which: fn(&mut Inner) -> &mut Cb) {
    let f = which(&mut c.borrow_mut()).take();
    if let Some(mut f) = f {
        f();
        let mut i = c.borrow_mut();
        let slot = which(&mut i);
        if slot.is_none() {
            *slot = Some(f);
        }
    }
}

fn loaded(pcm: &Arc<Pcm>) {
    let k = key(pcm);
    let Some(c) = OWNERS.with(|o| o.borrow().iter().find(|x| x.0 == k).and_then(|x| x.1.upgrade())) else { return };
    fire(&c, |i| &mut i.on_status);
    let still = c.borrow().pcm.as_ref().is_some_and(|p| Arc::ptr_eq(p, pcm));
    if !still {
        return;
    }
    let (pending, gain, loops) = {
        let i = c.borrow();
        (i.pending, i.pending_gain, i.pending_loops)
    };
    c.borrow_mut().pending = false;
    if pending && pcm.status.load(Ordering::Acquire) == READY {
        Clip::play_of(&c, gain, loops);
    }
}

/// A short sound, decoded whole. Frame-thread only.
pub struct Clip {
    inner: Rc<RefCell<Inner>>,
}

impl Default for Clip {
    fn default() -> Clip {
        Clip::new()
    }
}

impl Clip {
    pub fn new() -> Clip {
        Clip { inner: Rc::new(RefCell::new(Inner { pcm: None, source: String::new(), voices: Vec::new(), pending_loops: 0, pending_gain: 1.0, pending: false, on_status: None, on_stopped: None, on_started: None })) }
    }

    pub fn load(&self, source: &str) {
        self.stop();
        {
            let mut i = self.inner.borrow_mut();
            if let Some(p) = i.pcm.take() {
                let k = key(&p);
                OWNERS.with(|o| o.borrow_mut().retain(|x| x.0 != k));
            }
            i.pending = false;
            i.source = source.to_string();
            if !source.is_empty() {
                let pcm = Arc::new(Pcm { status: AtomicI32::new(LOADING), ..Default::default() });
                OWNERS.with(|o| o.borrow_mut().push((key(&pcm), Rc::downgrade(&self.inner))));
                i.pcm = Some(pcm.clone());
                let s = source.to_string();
                let _ = std::thread::Builder::new().name("rdil-audio-clip".into()).spawn(move || load_worker(pcm, s));
            }
        }
        fire(&self.inner, |i| &mut i.on_status);
    }

    pub fn status(&self) -> ClipStatus {
        match self.inner.borrow().pcm.as_ref().map(|p| p.status.load(Ordering::Acquire)) {
            None => ClipStatus::Null,
            Some(READY) => ClipStatus::Ready,
            Some(ERROR) => ClipStatus::Error,
            Some(_) => ClipStatus::Loading,
        }
    }

    pub fn source(&self) -> String {
        self.inner.borrow().source.clone()
    }

    pub fn error(&self) -> String {
        if self.status() != ClipStatus::Error {
            return String::new();
        }
        self.inner.borrow().pcm.as_ref().map(|p| p.body().0.clone()).unwrap_or_default()
    }

    pub fn duration_ms(&self) -> i64 {
        if self.status() != ClipStatus::Ready {
            return 0;
        }
        let i = self.inner.borrow();
        let Some(p) = &i.pcm else { return 0 };
        let b = p.body();
        if b.1 <= 0 {
            return 0;
        }
        (b.3.len() / b.2 as usize) as i64 * 1000 / i64::from(b.1)
    }

    /// Plays it `loops` times through (-1 forever) at `gain`; a play() while loading plays
    /// once it has loaded. The voice, or 0.
    pub fn play(&self, gain: f32, loops: i32) -> VoiceId {
        Self::play_of(&self.inner, gain, loops)
    }

    fn play_of(c: &Rc<RefCell<Inner>>, gain: f32, loops: i32) -> VoiceId {
        let (status, pcm) = {
            let i = c.borrow();
            (i.pcm.as_ref().map(|p| p.status.load(Ordering::Acquire)), i.pcm.clone())
        };
        if status == Some(LOADING) {
            let mut i = c.borrow_mut();
            i.pending = true;
            i.pending_gain = gain;
            i.pending_loops = loops;
            return 0;
        }
        let (Some(READY), Some(pcm)) = (status, pcm) else { return 0 };
        let (rate, ch, samples) = {
            let b = pcm.body();
            (b.1, b.2 as usize, b.3.clone())
        };
        let weak = Rc::downgrade(c);
        let id = mixer::play(
            Box::new(ClipVoice { samples, rate, ch, loops: if loops == 0 { 1 } else { loops }, at: 0 }),
            gain,
            Some(Box::new(move || {
                if let Some(c) = weak.upgrade() {
                    Clip::voice_done(&c);
                }
            })),
        );
        if id != 0 {
            let was = !c.borrow().voices.is_empty();
            c.borrow_mut().voices.push(id);
            if !was {
                fire(c, |i| &mut i.on_started);
            }
        }
        id
    }

    fn voice_done(c: &Rc<RefCell<Inner>>) {
        let (had, now_empty) = {
            let mut i = c.borrow_mut();
            let had = !i.voices.is_empty();
            i.voices.retain(|&v| mixer::active(v));
            (had, i.voices.is_empty())
        };
        if had && now_empty {
            fire(c, |i| &mut i.on_stopped);
        }
    }

    /// Stops every voice this clip started.
    pub fn stop(&self) {
        let mut i = self.inner.borrow_mut();
        for &v in &i.voices {
            mixer::stop(v);
        }
        i.pending = false;
    }

    pub fn playing(&self) -> bool {
        !self.inner.borrow().voices.is_empty()
    }

    /// The gain of the voices playing now.
    pub fn set_gain(&self, gain: f32) {
        for &v in &self.inner.borrow().voices {
            mixer::set_gain(v, gain);
        }
    }

    pub fn on_status(&self, f: impl FnMut() + 'static) {
        self.inner.borrow_mut().on_status = Some(Box::new(f));
    }
    /// Each time the last of its voices ends.
    pub fn on_stopped(&self, f: impl FnMut() + 'static) {
        self.inner.borrow_mut().on_stopped = Some(Box::new(f));
    }
    /// Each time the first of its voices starts.
    pub fn on_started(&self, f: impl FnMut() + 'static) {
        self.inner.borrow_mut().on_started = Some(Box::new(f));
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        let i = self.inner.borrow();
        if let Some(p) = &i.pcm {
            let k = key(p);
            OWNERS.with(|o| o.borrow_mut().retain(|x| x.0 != k));
        }
        for &v in &i.voices {
            mixer::stop(v);
        }
    }
}
