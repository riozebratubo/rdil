//! Player: a file or asset, streamed (DIL's dil_audio_player.cpp). Decodes on a thread
//! of its own, about half a second ahead of the audio thread, and plays through the
//! mixer. One Player is one sound at a time; two Players play together.
//!
//! What the frame thread, the decoder and the voice share (`Shared`) is DIL's: a seek is
//! a request number the voice flushes for and the decoder answers; `reader` names the
//! voice allowed to read (stop() revokes it); `busy` lets one side at a time touch the
//! ring's reading end.

use crate::decode::{open_decoder, open_source};
use crate::dsp::SampleRing;
use crate::mixer::{self, Voice, VoiceId};
use crate::{focus, held};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerStatus {
    NoMedia,
    Loading,
    Loaded,
    EndOfMedia,
    Invalid,
}

const LOADING: i32 = 1;
const LOADED: i32 = 2;
const INVALID: i32 = 4;

#[derive(Default)]
struct Shared {
    source: String,
    quit: AtomicBool,
    status: AtomicI32,
    rate: AtomicI32,
    channels: AtomicI32,
    /// frames, 0 when unknown
    length: AtomicU64,
    error: Mutex<String>,
    ring: OnceLock<Arc<SampleRing>>,
    /// the worker wrote the last frame of the last loop
    eof: AtomicBool,
    /// -1 forever
    loops_left: AtomicI32,
    seek_req: AtomicU32,
    flushed: AtomicU32,
    handled: AtomicU32,
    /// the ring's write position when `handled` was set
    seek_w: AtomicUsize,
    /// the reader's: the seek it skipped to seek_w for
    skipped: AtomicU32,
    seek_to: AtomicU64,
    base: AtomicU64,
    consumed: AtomicU64,
    /// pulls the ring could not fill
    starved: AtomicU64,
    reader: AtomicU32,
    busy: AtomicBool,
    mu: Mutex<()>,
    cv: Condvar,
}

impl Shared {
    fn set_error(&self, e: &str) {
        *self.error.lock().unwrap_or_else(|p| p.into_inner()) = e.to_string();
    }
    fn wait(&self, ms: u64) {
        let g = self.mu.lock().unwrap_or_else(|p| p.into_inner());
        let _ = self.cv.wait_timeout(g, Duration::from_millis(ms));
    }
}

type Cb0 = Option<Box<dyn FnMut()>>;

struct Inner {
    sh: Option<Arc<Shared>>,
    source: String,
    voice: VoiceId,
    state: PlayerState,
    volume: f32,
    muted: bool,
    loops: i32,
    request_focus: bool,
    has_focus: bool,
    focus_id: i32,
    generation: u32,
    /// played through to the end: EndOfMedia until play(), seek, stop() or open()
    at_end: bool,
    /// the live voice's reader id
    rid: u32,
    next_reader: u32,
    on_finished: Cb0,
    on_error: Option<Box<dyn FnMut(&str)>>,
    on_loaded: Cb0,
    on_focus_lost: Option<Box<dyn FnMut(bool, bool)>>,
    on_focus_gained: Cb0,
}

thread_local! {
    /// each live Shared's owner, on the frame thread (DIL's `owner` pointer)
    static OWNERS: RefCell<Vec<(usize, Weak<RefCell<Inner>>)>> = const { RefCell::new(Vec::new()) };
}

fn key(sh: &Arc<Shared>) -> usize {
    Arc::as_ptr(sh) as usize
}

fn owner_of(sh: &Arc<Shared>) -> Option<Rc<RefCell<Inner>>> {
    let k = key(sh);
    OWNERS.with(|o| o.borrow().iter().find(|x| x.0 == k).and_then(|x| x.1.upgrade()))
}

fn disown(sh: &Arc<Shared>) {
    let k = key(sh);
    OWNERS.with(|o| o.borrow_mut().retain(|x| x.0 != k));
}

/// A seek's flush done here when no voice is reading (the voice does it otherwise).
fn flush_here(sh: &Shared) {
    if sh.reader.load(Ordering::Acquire) != 0 || sh.busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        return;
    }
    let req = sh.seek_req.load(Ordering::Acquire);
    if sh.flushed.load(Ordering::Relaxed) != req {
        if let Some(r) = sh.ring.get() {
            r.drain();
        }
        sh.consumed.store(0, Ordering::Relaxed);
        sh.flushed.store(req, Ordering::Release);
    }
    sh.busy.store(false, Ordering::Release);
}

fn worker(sh: Arc<Shared>, generation: u32) {
    let dec = open_source(&sh.source).and_then(open_decoder);
    let mut dec = match dec {
        Ok(d) => d,
        Err(e) => {
            sh.set_error(&e);
            sh.status.store(INVALID, Ordering::Release);
            crate::post(move |_cx| loaded(&sh, generation));
            return;
        }
    };
    let ch = dec.channels() as usize;
    // about half a second
    let ring = SampleRing::new(dec.sample_rate() as usize * ch / 2 + 4096);
    let _ = sh.ring.set(ring.clone());
    sh.rate.store(dec.sample_rate(), Ordering::Release);
    sh.channels.store(ch as i32, Ordering::Release);
    sh.length.store(dec.length(), Ordering::Release);
    sh.status.store(LOADED, Ordering::Release);
    {
        let sh = sh.clone();
        crate::post(move |_cx| loaded(&sh, generation));
    }
    const CHUNK: usize = 1024;
    let mut buf = vec![0.0f32; CHUNK * ch];
    let (mut have, mut at) = (0usize, 0usize);
    let (mut from_start, mut pass_frames) = (true, 0u64);
    while !sh.quit.load(Ordering::Acquire) {
        let req = sh.seek_req.load(Ordering::Acquire);
        if req != sh.handled.load(Ordering::Acquire) {
            if sh.flushed.load(Ordering::Acquire) != req {
                sh.wait(2);
                continue;
            }
            let to = sh.seek_to.load(Ordering::Acquire);
            dec.seek(to);
            from_start = to == 0;
            pass_frames = 0;
            have = 0;
            at = 0;
            sh.eof.store(false, Ordering::Release);
            // before `handled`: the voice reads it after
            sh.seek_w.store(ring.written(), Ordering::Release);
            sh.handled.store(req, Ordering::Release);
        }
        if have == 0 && !sh.eof.load(Ordering::Acquire) {
            have = dec.read(&mut buf, CHUNK);
            at = 0;
            pass_frames += have as u64;
            if have < CHUNK {
                let left = sh.loops_left.load(Ordering::Acquire);
                let empty = from_start && pass_frames == 0;
                if left != 1 && left != 0 && !empty {
                    from_start = true;
                    pass_frames = 0;
                    if left > 1 {
                        sh.loops_left.store(left - 1, Ordering::Release);
                    }
                    dec.seek(0);
                    if have == 0 {
                        continue;
                    }
                } else if have == 0 {
                    sh.eof.store(true, Ordering::Release);
                    continue;
                } else {
                    // the last chunk: all of it in before eof is said
                    at += ring.write(&buf[..have * ch], ch) / ch;
                    while at < have && !sh.quit.load(Ordering::Acquire) && sh.seek_req.load(Ordering::Acquire) == sh.handled.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(5));
                        at += ring.write(&buf[at * ch..have * ch], ch) / ch;
                    }
                    if at >= have {
                        sh.eof.store(true, Ordering::Release);
                    }
                    have = 0;
                    at = 0;
                    continue;
                }
            }
        }
        if have > at {
            let w = ring.write(&buf[at * ch..have * ch], ch);
            at += w / ch;
            if at >= have {
                have = 0;
                at = 0;
            }
            if w > 0 {
                continue;
            }
        }
        sh.wait(8);
    }
}

struct PlayerVoice {
    sh: Arc<Shared>,
    id: u32,
    rate: i32,
    ch: usize,
    ring: Arc<SampleRing>,
}

impl PlayerVoice {
    fn pull_locked(&mut self, out: &mut [f32], frames: usize) -> usize {
        let sh = &*self.sh;
        let ch = self.ch;
        if sh.reader.load(Ordering::Acquire) != self.id {
            return 0;
        }
        let req = sh.seek_req.load(Ordering::Acquire);
        if sh.flushed.load(Ordering::Relaxed) != req {
            self.ring.drain();
            sh.consumed.store(0, Ordering::Relaxed);
            sh.flushed.store(req, Ordering::Release);
        }
        if sh.handled.load(Ordering::Acquire) != req {
            out[..frames * ch].fill(0.0);
            return frames;
        }
        if sh.skipped.load(Ordering::Relaxed) != req {
            self.ring.skip_to(sh.seek_w.load(Ordering::Acquire));
            sh.skipped.store(req, Ordering::Relaxed);
        }
        let eof = sh.eof.load(Ordering::Acquire);
        let got = self.ring.read(&mut out[..frames * ch]) / ch;
        sh.consumed.fetch_add(got as u64, Ordering::Relaxed);
        if got < frames {
            if eof && self.ring.readable() == 0 {
                // the end
                return got;
            }
            out[got * ch..frames * ch].fill(0.0);
            sh.starved.fetch_add(1, Ordering::Relaxed);
        }
        frames
    }
}

impl Voice for PlayerVoice {
    fn sample_rate(&self) -> i32 {
        self.rate
    }
    fn channels(&self) -> i32 {
        self.ch as i32
    }
    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        if self.sh.reader.load(Ordering::Acquire) != self.id {
            // stop() revoked this voice: it ends
            return 0;
        }
        if self.sh.busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            out[..frames * self.ch].fill(0.0);
            return frames;
        }
        let n = self.pull_locked(out, frames);
        self.sh.busy.store(false, Ordering::Release);
        n
    }
}

/// On the frame thread: the decoder opened the source (or could not).
fn loaded(sh: &Arc<Shared>, generation: u32) {
    let Some(p) = owner_of(sh) else { return };
    {
        let i = p.borrow();
        if !i.sh.as_ref().is_some_and(|s| Arc::ptr_eq(s, sh)) || i.generation != generation {
            return;
        }
    }
    if sh.status.load(Ordering::Acquire) == INVALID {
        p.borrow_mut().state = PlayerState::Stopped;
        Player::drop_focus_of(&p);
        let e = sh.error.lock().unwrap_or_else(|x| x.into_inner()).clone();
        fire_error(&p, &e);
        return;
    }
    fire(&p, |i| &mut i.on_loaded);
    if owner_of(sh).is_none_or(|q| !Rc::ptr_eq(&q, &p)) {
        // the handler let the Player go
        return;
    }
    let start = {
        let i = p.borrow();
        i.state == PlayerState::Playing && i.voice == 0
    };
    if start {
        Player::start_voice_of(&p);
    }
}

/// A callback taken out while it runs (it may use the Player), put back after.
fn fire(p: &Rc<RefCell<Inner>>, which: fn(&mut Inner) -> &mut Cb0) {
    let f = which(&mut p.borrow_mut()).take();
    if let Some(mut f) = f {
        f();
        let mut i = p.borrow_mut();
        let slot = which(&mut i);
        if slot.is_none() {
            *slot = Some(f);
        }
    }
}

fn fire_error(p: &Rc<RefCell<Inner>>, e: &str) {
    let f = p.borrow_mut().on_error.take();
    if let Some(mut f) = f {
        f(e);
        let mut i = p.borrow_mut();
        if i.on_error.is_none() {
            i.on_error = Some(f);
        }
    }
}

/// A file or asset, streamed through the mixer. Frame-thread only.
pub struct Player {
    inner: Rc<RefCell<Inner>>,
}

impl Default for Player {
    fn default() -> Player {
        Player::new()
    }
}

impl Player {
    pub fn new() -> Player {
        Player {
            inner: Rc::new(RefCell::new(Inner {
                sh: None,
                source: String::new(),
                voice: 0,
                state: PlayerState::Stopped,
                volume: 1.0,
                muted: false,
                loops: 1,
                request_focus: true,
                has_focus: false,
                focus_id: 0,
                generation: 0,
                at_end: false,
                rid: 0,
                next_reader: 0,
                on_finished: None,
                on_error: None,
                on_loaded: None,
                on_focus_lost: None,
                on_focus_gained: None,
            })),
        }
    }

    fn let_go(i: &mut Inner) {
        if let Some(sh) = i.sh.take() {
            disown(&sh);
            sh.quit.store(true, Ordering::Release);
            sh.cv.notify_all();
        }
    }

    /// Names what to play; loading starts at once on the decoding thread (duration_ms()
    /// is known before play()). Stops what was playing.
    pub fn open(&self, source: &str) {
        {
            let mut i = self.inner.borrow_mut();
            if i.voice != 0 {
                mixer::stop(i.voice);
            }
            i.voice = 0;
            i.rid = 0;
            i.state = PlayerState::Stopped;
            i.at_end = false;
        }
        Self::drop_focus_of(&self.inner);
        let mut i = self.inner.borrow_mut();
        Self::let_go(&mut i);
        i.source = source.to_string();
        i.generation += 1;
        if source.is_empty() {
            return;
        }
        let sh = Arc::new(Shared { source: source.to_string(), status: AtomicI32::new(LOADING), loops_left: AtomicI32::new(i.loops), ..Default::default() });
        OWNERS.with(|o| o.borrow_mut().push((key(&sh), Rc::downgrade(&self.inner))));
        i.sh = Some(sh.clone());
        let generation = i.generation;
        let _ = std::thread::Builder::new().name("rdil-audio-player".into()).spawn(move || worker(sh, generation));
    }

    pub fn source(&self) -> String {
        self.inner.borrow().source.clone()
    }

    fn start_voice_of(p: &Rc<RefCell<Inner>>) {
        let (sh, generation, vol) = {
            let i = p.borrow();
            let Some(sh) = i.sh.clone() else { return };
            if sh.status.load(Ordering::Acquire) != LOADED {
                return;
            }
            (sh, i.generation, if i.muted { 0.0 } else { i.volume })
        };
        let Some(ring) = sh.ring.get().cloned() else { return };
        let id = {
            let mut i = p.borrow_mut();
            i.next_reader += 1;
            i.next_reader
        };
        sh.reader.store(id, Ordering::Release);
        p.borrow_mut().rid = id;
        let weak = Rc::downgrade(p);
        let v = PlayerVoice { sh: sh.clone(), id, rate: sh.rate.load(Ordering::Acquire), ch: sh.channels.load(Ordering::Acquire) as usize, ring };
        let voice = mixer::play(
            Box::new(v),
            vol,
            Some(Box::new(move || {
                if let Some(p) = weak.upgrade() {
                    Player::voice_ended(&p, generation, id);
                }
            })),
        );
        p.borrow_mut().voice = voice;
        if voice == 0 {
            p.borrow_mut().state = PlayerState::Stopped;
            sh.reader.store(0, Ordering::Release);
            let e = mixer::error();
            sh.set_error(&e);
            fire_error(p, &e);
        }
    }

    fn rewind(sh: &Shared, loops: i32) {
        sh.loops_left.store(loops, Ordering::Release);
        sh.base.store(0, Ordering::Release);
        sh.seek_to.store(0, Ordering::Release);
        sh.seek_req.fetch_add(1, Ordering::AcqRel);
        flush_here(sh);
        sh.cv.notify_all();
    }

    fn voice_ended(p: &Rc<RefCell<Inner>>, generation: u32, rid: u32) {
        let (sh, loops) = {
            let i = p.borrow();
            if generation != i.generation {
                return;
            }
            if rid != i.rid || i.voice == 0 {
                if let Some(sh) = &i.sh {
                    flush_here(sh);
                }
                return;
            }
            (i.sh.clone(), i.loops)
        };
        {
            let mut i = p.borrow_mut();
            i.voice = 0;
            i.rid = 0;
        }
        if let Some(sh) = &sh {
            sh.reader.store(0, Ordering::Release);
        }
        if p.borrow().state == PlayerState::Stopped {
            if let Some(sh) = &sh {
                flush_here(sh);
            }
            return;
        }
        {
            let mut i = p.borrow_mut();
            i.state = PlayerState::Stopped;
            i.at_end = true;
        }
        Self::drop_focus_of(p);
        if let Some(sh) = &sh {
            Self::rewind(sh, loops);
        }
        fire(p, |i| &mut i.on_finished);
    }

    pub fn play(&self) {
        let p = &self.inner;
        let (sh, state, voice) = {
            let i = p.borrow();
            (i.sh.clone(), i.state, i.voice)
        };
        let Some(sh) = sh else { return };
        if sh.status.load(Ordering::Acquire) == INVALID {
            fire_error(p, &self.error());
            return;
        }
        if state == PlayerState::Playing {
            return;
        }
        p.borrow_mut().at_end = false;
        self.take_focus();
        if state == PlayerState::Paused && voice != 0 {
            p.borrow_mut().state = PlayerState::Playing;
            mixer::set_paused(voice, false);
            return;
        }
        p.borrow_mut().state = PlayerState::Playing;
        if voice == 0 {
            Self::start_voice_of(p);
        }
    }

    pub fn pause(&self) {
        let mut i = self.inner.borrow_mut();
        if i.state != PlayerState::Playing {
            return;
        }
        i.state = PlayerState::Paused;
        if i.voice != 0 {
            mixer::set_paused(i.voice, true);
        }
    }

    /// And back to the start.
    pub fn stop(&self) {
        let (sh, loops) = {
            let mut i = self.inner.borrow_mut();
            i.at_end = false;
            if i.state == PlayerState::Stopped && i.voice == 0 {
                return;
            }
            i.state = PlayerState::Stopped;
            if let Some(sh) = &i.sh {
                // the voice ends at its next pull
                sh.reader.store(0, Ordering::Release);
            }
            if i.voice != 0 {
                mixer::stop(i.voice);
            }
            i.voice = 0;
            i.rid = 0;
            (i.sh.clone(), i.loops)
        };
        Self::drop_focus_of(&self.inner);
        if let Some(sh) = &sh {
            Self::rewind(sh, loops);
        }
    }

    pub fn seek_ms(&self, ms: i64) {
        let (sh, voice) = {
            let mut i = self.inner.borrow_mut();
            i.at_end = false;
            (i.sh.clone(), i.voice)
        };
        let Some(sh) = sh else { return };
        let rate = sh.rate.load(Ordering::Acquire);
        let at = if rate > 0 { ms.max(0) as f64 * f64::from(rate) / 1000.0 } else { 0.0 };
        let mut frame = if at >= 4.0e18 { 4_000_000_000_000_000_000u64 } else { at as u64 };
        let len = sh.length.load(Ordering::Acquire);
        if len > 0 && frame > len {
            frame = len;
        }
        sh.base.store(frame, Ordering::Release);
        sh.seek_to.store(frame, Ordering::Release);
        sh.seek_req.fetch_add(1, Ordering::AcqRel);
        if voice == 0 {
            flush_here(&sh);
        }
        sh.cv.notify_all();
    }

    pub fn state(&self) -> PlayerState {
        self.inner.borrow().state
    }

    pub fn status(&self) -> PlayerStatus {
        let i = self.inner.borrow();
        let Some(sh) = &i.sh else { return PlayerStatus::NoMedia };
        match sh.status.load(Ordering::Acquire) {
            LOADED if i.at_end => PlayerStatus::EndOfMedia,
            LOADED => PlayerStatus::Loaded,
            INVALID => PlayerStatus::Invalid,
            _ => PlayerStatus::Loading,
        }
    }

    pub fn position_ms(&self) -> i64 {
        let i = self.inner.borrow();
        let Some(sh) = &i.sh else { return 0 };
        let rate = sh.rate.load(Ordering::Acquire);
        if rate <= 0 {
            return 0;
        }
        let mut f = sh.base.load(Ordering::Acquire);
        if sh.flushed.load(Ordering::Acquire) == sh.seek_req.load(Ordering::Acquire) {
            f += sh.consumed.load(Ordering::Relaxed);
        }
        let len = sh.length.load(Ordering::Acquire);
        if len > 0 {
            f = if i.loops == 1 { f.min(len) } else { f % len };
        }
        (f * 1000 / rate as u64) as i64
    }

    /// 0 until known.
    pub fn duration_ms(&self) -> i64 {
        let i = self.inner.borrow();
        let Some(sh) = &i.sh else { return 0 };
        let rate = sh.rate.load(Ordering::Acquire);
        if rate > 0 { (sh.length.load(Ordering::Acquire) * 1000 / rate as u64) as i64 } else { 0 }
    }

    pub fn error(&self) -> String {
        self.inner.borrow().sh.as_ref().map(|sh| sh.error.lock().unwrap_or_else(|p| p.into_inner()).clone()).unwrap_or_default()
    }

    fn apply_gain(&self) {
        let i = self.inner.borrow();
        if i.voice != 0 {
            mixer::set_gain(i.voice, if i.muted { 0.0 } else { i.volume });
        }
    }

    /// 0..1, linear.
    pub fn set_volume(&self, v: f32) {
        self.inner.borrow_mut().volume = v.clamp(0.0, 1.0);
        self.apply_gain();
    }
    pub fn volume(&self) -> f32 {
        self.inner.borrow().volume
    }
    pub fn set_muted(&self, m: bool) {
        self.inner.borrow_mut().muted = m;
        self.apply_gain();
    }
    pub fn muted(&self) -> bool {
        self.inner.borrow().muted
    }

    /// How many times to play it through: 1 (the default), N, or -1 forever.
    pub fn set_loops(&self, n: i32) {
        let mut i = self.inner.borrow_mut();
        i.loops = if n == 0 { 1 } else { n };
        if let Some(sh) = &i.sh {
            sh.loops_left.store(i.loops, Ordering::Release);
        }
    }
    pub fn loops(&self) -> i32 {
        self.inner.borrow().loops
    }

    /// Android's audio focus: with it on (the default), play() asks for focus.
    pub fn set_request_focus(&self, on: bool) {
        self.inner.borrow_mut().request_focus = on;
    }
    pub fn request_focus(&self) -> bool {
        self.inner.borrow().request_focus
    }

    pub fn on_finished(&self, f: impl FnMut() + 'static) {
        self.inner.borrow_mut().on_finished = Some(Box::new(f));
    }
    pub fn on_error(&self, f: impl FnMut(&str) + 'static) {
        self.inner.borrow_mut().on_error = Some(Box::new(f));
    }
    pub fn on_loaded(&self, f: impl FnMut() + 'static) {
        self.inner.borrow_mut().on_loaded = Some(Box::new(f));
    }
    /// transient: the loss is expected to end; can_duck: playing on, quieter, is fine.
    pub fn on_focus_lost(&self, f: impl FnMut(bool, bool) + 'static) {
        self.inner.borrow_mut().on_focus_lost = Some(Box::new(f));
    }
    pub fn on_focus_gained(&self, f: impl FnMut() + 'static) {
        self.inner.borrow_mut().on_focus_gained = Some(Box::new(f));
    }

    /// Pulls the ring could not fill (a decoder too slow): for tests.
    pub fn starved(&self) -> u64 {
        self.inner.borrow().sh.as_ref().map_or(0, |s| s.starved.load(Ordering::Relaxed))
    }

    fn take_focus(&self) {
        {
            let i = self.inner.borrow();
            if !i.request_focus || i.has_focus {
                return;
            }
        }
        let weak = Rc::downgrade(&self.inner);
        let id = focus::request(move |c| {
            let Some(p) = weak.upgrade() else { return };
            if c == focus::Change::Gained {
                fire(&p, |i| &mut i.on_focus_gained);
            } else {
                let f = p.borrow_mut().on_focus_lost.take();
                if let Some(mut f) = f {
                    f(c != focus::Change::Lost, c == focus::Change::LostTransientCanDuck);
                    let mut i = p.borrow_mut();
                    if i.on_focus_lost.is_none() {
                        i.on_focus_lost = Some(f);
                    }
                }
            }
        });
        let mut i = self.inner.borrow_mut();
        i.focus_id = id;
        i.has_focus = id != 0;
        if !i.has_focus {
            // refused: a loss, heard at the next frame
            let weak = Rc::downgrade(&self.inner);
            let h = held::keep(Box::new(move || {
                if let Some(p) = weak.upgrade() {
                    let f = p.borrow_mut().on_focus_lost.take();
                    if let Some(mut f) = f {
                        f(true, false);
                        let mut i = p.borrow_mut();
                        if i.on_focus_lost.is_none() {
                            i.on_focus_lost = Some(f);
                        }
                    }
                }
            }));
            crate::post(move |_cx| held::run(h));
        }
    }

    fn drop_focus_of(p: &Rc<RefCell<Inner>>) {
        let id = {
            let mut i = p.borrow_mut();
            if !i.has_focus {
                return;
            }
            i.has_focus = false;
            std::mem::take(&mut i.focus_id)
        };
        focus::abandon(id);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let voice = self.inner.borrow().voice;
        if voice != 0 {
            mixer::stop(voice);
        }
        Self::drop_focus_of(&self.inner);
        Self::let_go(&mut self.inner.borrow_mut());
    }
}
