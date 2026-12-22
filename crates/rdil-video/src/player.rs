//! One video playing (DIL's dil_video_player.h Player): a thread demuxing and decoding
//! the file ahead into a short queue, the clock the frame thread moves, and the sound in
//! a ring the mixer drains, which follows the picture. On the GPU where it can (gpu_*.rs).

use crate::ff::{File, Packet};
use crate::{convert, gpu};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// frames decoded ahead
const QUEUE_MAX: usize = 6;
pub(crate) const AUDIO_RATE: i32 = 48000;
/// two seconds of stereo samples
const AUDIO_RING: usize = AUDIO_RATE as usize * 2 * 2;

/// An f64 in an atomic.
#[derive(Default)]
pub(crate) struct AtomicF64(AtomicU64);

impl AtomicF64 {
    pub(crate) fn load(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::Relaxed))
    }
    pub(crate) fn store(&self, v: f64) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
}

/// One decoded picture, waiting for its time.
pub struct Frame {
    /// straight RGBA, opaque; empty for one of the GPU's
    pub rgba: Vec<u8>,
    pub(crate) gpu: Option<gpu::Picture>,
    pub w: i32,
    pub h: i32,
    /// seconds on the player's clock, loops included
    pub pts: f64,
}

/// The sound: a ring the decoder fills and the mixer drains, held to the picture's clock
/// (DIL's video Voice).
pub(crate) struct Ring {
    /// the picture's clock: the sound follows it
    pub(crate) clock: AtomicF64,
    buf: Vec<AtomicU32>,
    read: AtomicU64,
    write: AtomicU64,
    flush_to: AtomicU64,
    /// sample time of ring position 0
    origin: AtomicI64,
}

impl Ring {
    fn new() -> Ring {
        Ring { clock: AtomicF64::default(), buf: (0..AUDIO_RING).map(|_| AtomicU32::new(0)).collect(), read: AtomicU64::new(0), write: AtomicU64::new(0), flush_to: AtomicU64::new(0), origin: AtomicI64::new(0) }
    }

    /// Decoder thread. False when `give_up` came true while waiting for room.
    fn write(&self, s: &[f32], pts: f64, give_up: &dyn Fn() -> bool) -> bool {
        let rate = i64::from(AUDIO_RATE);
        let w = self.write.load(Ordering::Relaxed);
        let now = (pts * rate as f64).round() as i64;
        let was = (w / 2) as i64 + self.origin.load(Ordering::Relaxed);
        if (now - was).abs() > rate / 20 {
            // a seek, or a loop
            self.origin.store(now - (w / 2) as i64, Ordering::Relaxed);
        }
        let mut s = s;
        while !s.is_empty() {
            let at = self.write.load(Ordering::Relaxed);
            let room = self.buf.len() - (at - self.read.load(Ordering::Acquire)) as usize;
            if room == 0 {
                if give_up() {
                    return false;
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
                continue;
            }
            let pos = (at % self.buf.len() as u64) as usize;
            let n = s.len().min(room).min(self.buf.len() - pos);
            for (slot, v) in self.buf[pos..pos + n].iter().zip(&s[..n]) {
                slot.store(v.to_bits(), Ordering::Relaxed);
            }
            s = &s[n..];
            self.write.store(at + n as u64, Ordering::Release);
        }
        true
    }

    /// What is queued is no longer wanted (a seek): the audio thread drops it.
    fn flush(&self) {
        self.flush_to.store(self.write.load(Ordering::Acquire), Ordering::Release);
    }

    fn pull(&self, out: &mut [f32], frames: usize) -> usize {
        let rate = f64::from(AUDIO_RATE);
        let flush_at = self.flush_to.swap(0, Ordering::AcqRel);
        if flush_at != 0 {
            self.read.store(flush_at, Ordering::Release);
        }
        let mut r = self.read.load(Ordering::Acquire);
        let w = self.write.load(Ordering::Acquire);
        let here = ((r / 2) as i64 + self.origin.load(Ordering::Relaxed)) as f64 / rate;
        let lead = here - self.clock.load();
        let want = (frames * 2).min(out.len());
        if w == r || lead > 0.05 {
            // early, or nothing yet
            out[..want].fill(0.0);
            return frames;
        }
        if lead < -0.08 {
            // behind the picture: catch up by what is behind
            r += (w - r).min((-lead * rate) as u64 * 2);
        }
        let have = ((w - r) as usize).min(want);
        for (i, o) in out[..have].iter_mut().enumerate() {
            *o = f32::from_bits(self.buf[((r + i as u64) % self.buf.len() as u64) as usize].load(Ordering::Relaxed));
        }
        out[have..want].fill(0.0);
        self.read.store(r + have as u64, Ordering::Release);
        frames
    }
}

struct Voice(Arc<Ring>);

impl rdil_audio::mixer::Voice for Voice {
    fn sample_rate(&self) -> i32 {
        AUDIO_RATE
    }
    fn channels(&self) -> i32 {
        2
    }
    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        self.0.pull(out, frames)
    }
}

/// What the two threads share under the lock.
struct Inner {
    queue: VecDeque<Frame>,
    quit: bool,
    want_loop: bool,
    seek_to: f64,
    voice_for_decoder: Option<Arc<Ring>>,
    error: String,
    failed: bool,
    /// played out and not looping: nothing more will come
    ended: bool,
    target_w: i32,
    target_h: i32,
}

struct Shared {
    m: Mutex<Inner>,
    cv: Condvar,
    clock: AtomicF64,
    duration: AtomicF64,
    has_audio: AtomicBool,
    want_audio: AtomicBool,
    rotation: AtomicI32,
    disp_w: AtomicI32,
    disp_h: AtomicI32,
    hdr: AtomicBool,
    quit: AtomicBool,
    /// the GPU's route failed where it is shown, or converted: on with the CPU
    want_cpu: AtomicBool,
    on_gpu: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.m.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_error(&self, e: &str) {
        let mut g = self.lock();
        g.error = e.to_string();
        g.failed = true;
    }
}

pub struct Player {
    path: String,
    sh: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
    // the frame thread's (and position())
    current: Option<Frame>,
    playing: bool,
    started: bool,
    shown_any: bool,
    /// started, and the clock held until the first frame is up
    awaiting_present: bool,
    presented: bool,
    base_pts: f64,
    base_wall: f64,
    paused_at: f64,
    last_pts: f64,
    muted: bool,
    voice_id: rdil_audio::mixer::VoiceId,
    voice: Option<Arc<Ring>>,
}

impl Player {
    pub fn new(path: &str) -> Player {
        let sh = Arc::new(Shared {
            m: Mutex::new(Inner { queue: VecDeque::new(), quit: false, want_loop: true, seek_to: -1.0, voice_for_decoder: None, error: String::new(), failed: false, ended: false, target_w: 1920, target_h: 1080 }),
            cv: Condvar::new(),
            clock: AtomicF64::default(),
            duration: AtomicF64::default(),
            has_audio: AtomicBool::new(false),
            want_audio: AtomicBool::new(false),
            rotation: AtomicI32::new(0),
            disp_w: AtomicI32::new(0),
            disp_h: AtomicI32::new(0),
            hdr: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            want_cpu: AtomicBool::new(false),
            on_gpu: AtomicBool::new(false),
        });
        gpu::note_renderer(); // the decoders' device is made beside it, on their thread
        let (s2, p2) = (sh.clone(), path.to_string());
        let thread = std::thread::Builder::new().name("rdil-video".into()).spawn(move || Decoder::run(s2, p2)).ok();
        Player { path: path.to_string(), sh, thread, current: None, playing: false, started: false, shown_any: false, awaiting_present: false, presented: false, base_pts: 0.0, base_wall: 0.0, paused_at: 0.0, last_pts: 0.0, muted: true, voice_id: 0, voice: None }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    /// The size software frames are converted to.
    pub fn set_target(&mut self, w: i32, h: i32) {
        let mut g = self.sh.lock();
        g.target_w = w;
        g.target_h = h;
    }

    pub fn set_playing(&mut self, on: bool, now: f64) {
        if on == self.playing {
            return;
        }
        self.playing = on;
        if on {
            self.base_pts = self.paused_at;
            self.base_wall = now;
        } else if self.started {
            self.paused_at = if self.awaiting_present { self.base_pts } else { self.base_pts + (now - self.base_wall) };
        }
        if self.voice_id != 0 {
            rdil_audio::mixer::set_paused(self.voice_id, !on);
        }
    }

    pub fn set_muted(&mut self, on: bool) {
        if on == self.muted {
            return;
        }
        // The file may still be opening: asked again next frame, rather than latched as
        // unmuted with nothing to hear for as long as this player lives.
        if !on && !self.sh.has_audio.load(Ordering::Relaxed) {
            return;
        }
        self.muted = on;
        if on {
            self.sh.want_audio.store(false, Ordering::Relaxed);
            if self.voice_id != 0 {
                rdil_audio::mixer::stop(self.voice_id);
            }
            self.voice_id = 0;
            self.voice = None;
        } else {
            // nothing of the sound is opened or decoded until here
            let ring = Arc::new(Ring::new());
            ring.clock.store(self.sh.clock.load());
            self.sh.lock().voice_for_decoder = Some(ring.clone());
            self.voice_id = rdil_audio::mixer::play(Box::new(Voice(ring.clone())), 1.0, None);
            if self.voice_id != 0 && !self.playing {
                rdil_audio::mixer::set_paused(self.voice_id, true);
            }
            self.voice = Some(ring);
            self.sh.want_audio.store(self.voice_id != 0, Ordering::Relaxed);
            self.sh.cv.notify_all();
        }
    }

    pub fn set_loop(&mut self, on: bool) {
        {
            let mut g = self.sh.lock();
            if g.want_loop == on {
                return;
            }
            g.want_loop = on;
        }
        self.sh.cv.notify_all();
    }

    pub fn seek(&mut self, seconds: f64) {
        {
            let mut g = self.sh.lock();
            g.queue.clear();
            g.seek_to = seconds.max(0.0);
        }
        // not past the end: position() reads the clock
        let d = self.sh.duration.load();
        let seconds = if d > 0.0 && seconds > d { d } else { seconds };
        self.started = false;
        self.paused_at = seconds;
        self.sh.clock.store(seconds);
        if let Some(v) = &self.voice {
            v.flush();
        }
        self.sh.cv.notify_all();
    }

    /// Back to the start, paused and muted (a warm player given back).
    pub fn rewind_to_warm(&mut self) {
        self.set_muted(true);
        self.playing = false;
        self.seek(0.0);
        self.shown_any = false;
        self.current = None;
    }

    /// current() has been put on screen: the clock may run.
    pub fn first_presented(&mut self) {
        self.presented = true;
    }

    /// Moves the clock to `now`. True when current() has become a newer frame. The second
    /// is the seconds until something changes, or -1 to look again soon.
    pub fn update(&mut self, now: f64) -> (bool, f64) {
        let mut fresh = false;
        let next_due;
        {
            let sh = self.sh.clone();
            let mut g = sh.lock();
            if !self.started {
                let Some(first) = g.queue.front() else {
                    return (false, if g.ended && !g.want_loop { 1e9 } else { -1.0 });
                };
                self.started = true;
                self.base_pts = first.pts;
                self.base_wall = now;
                self.paused_at = self.base_pts;
                self.awaiting_present = true;
                self.presented = false;
            }
            // The clock waits until the first frame is really on screen: getting it there
            // is slow the first time, and a clock already running would skip the opening
            // frames to catch up.
            if self.awaiting_present && (self.presented || now - self.base_wall > 1.0) {
                self.awaiting_present = false;
                if self.shown_any {
                    self.base_pts = self.last_pts;
                }
                self.base_wall = now;
                self.paused_at = self.base_pts;
            }
            let mut clock = if self.awaiting_present {
                self.base_pts
            } else if self.playing {
                self.base_pts + (now - self.base_wall)
            } else {
                self.paused_at
            };
            if self.playing && g.queue.is_empty() && self.shown_any && clock > self.last_pts + 0.05 {
                // the decoder is behind: the clock waits for it, rather than jumping after
                self.base_wall = now - (self.last_pts - self.base_pts);
                clock = self.last_pts;
            }
            while g.queue.front().is_some_and(|f| f.pts <= clock + 0.002) {
                let f = g.queue.pop_front();
                self.last_pts = f.as_ref().map_or(self.last_pts, |f| f.pts);
                self.current = f;
                fresh = true;
                self.shown_any = true;
            }
            sh.clock.store(clock);
            next_due = if !self.playing && self.shown_any {
                // nothing to do until something changes
                1e9
            } else if let Some(f) = g.queue.front() {
                (f.pts - clock).max(0.0)
            } else if g.ended && !g.want_loop {
                1e9
            } else {
                -1.0
            };
        }
        if let Some(v) = &self.voice {
            v.clock.store(self.sh.clock.load());
        }
        if fresh {
            self.sh.cv.notify_all();
        }
        (fresh, next_due)
    }

    pub fn current(&self) -> Option<&Frame> {
        self.current.as_ref()
    }

    pub fn has_frame(&self) -> bool {
        self.shown_any
    }

    /// Seconds into the file.
    pub fn position(&self) -> f64 {
        let (d, c) = (self.sh.duration.load(), self.sh.clock.load());
        // exactly the end is the end: a seek there would read 0.0 until the first frame
        // after it is up
        if d > 0.0 && c != d { c % d } else { c }
    }

    pub fn duration(&self) -> f64 {
        self.sh.duration.load()
    }

    pub fn has_audio(&self) -> bool {
        self.sh.has_audio.load(Ordering::Relaxed)
    }

    /// Why it cannot play, once it cannot.
    pub fn failed(&self) -> Option<String> {
        let g = self.sh.lock();
        g.failed.then(|| g.error.clone())
    }

    /// Clockwise degrees.
    pub fn rotation(&self) -> i32 {
        self.sh.rotation.load(Ordering::Relaxed)
    }

    /// Upright, (0, 0) until known.
    pub fn display_size(&self) -> (i32, i32) {
        (self.sh.disp_w.load(Ordering::Relaxed), self.sh.disp_h.load(Ordering::Relaxed))
    }

    /// Whether the GPU decodes it now.
    pub fn on_gpu(&self) -> bool {
        self.sh.on_gpu.load(Ordering::Relaxed)
    }

    /// One of the GPU's pictures could not be shown: decoded on the CPU from here on.
    pub(crate) fn fall_back_to_cpu(&self) {
        rdil_core::log::warning("video", &format!("the GPU route failed for {}: decoding on the CPU", self.path));
        self.sh.want_cpu.store(true, Ordering::Relaxed);
        self.sh.cv.notify_all();
    }

    pub fn hdr(&self) -> bool {
        self.sh.hdr.load(Ordering::Relaxed)
    }

    /// Stops the thread and waits for it (DIL's stop(), which retire() runs elsewhere).
    pub fn stop(&mut self) {
        self.sh.lock().quit = true;
        self.sh.quit.store(true, Ordering::Relaxed);
        self.sh.cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Player {
    /// Torn down on a thread of its own (DIL's retire()): the decoder may be mid-frame.
    fn drop(&mut self) {
        if self.voice_id != 0 {
            rdil_audio::mixer::stop(self.voice_id);
        }
        self.sh.lock().quit = true;
        self.sh.quit.store(true, Ordering::Relaxed);
        self.sh.cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = std::thread::Builder::new().name("rdil-video-retire".into()).spawn(move || {
                let _ = t.join();
            });
        }
    }
}

/// The decoding thread's state (DIL's Player members of that thread).
struct Decoder {
    sh: Arc<Shared>,
    f: File,
    loop_offset: f64,
    /// where this pass through the file ends
    run_end: f64,
    frame_dur: f64,
    /// a seek: frames before this are not shown
    drop_before: f64,
    /// pictures this decoder has given
    frames_out: i32,
    convert: gpu::Convert,
    audio_open: bool,
    pcm: Vec<f32>,
}

impl Decoder {
    fn run(sh: Arc<Shared>, path: String) {
        // (the libraries first: the device is FFmpeg's to hold)
        let device = crate::available().ok().filter(|()| std::env::var_os("DIL_VIDEO_CPU").is_none()).and_then(|()| gpu::decoder_device());
        let f = match File::open(&path, 0, device.as_ref()) {
            Ok(f) => f,
            Err(e) => return sh.set_error(&e),
        };
        let info = f.info();
        sh.duration.store(info.duration);
        sh.has_audio.store(info.has_audio != 0, Ordering::Relaxed);
        sh.rotation.store(info.rotation, Ordering::Relaxed);
        sh.disp_w.store(info.disp_w, Ordering::Relaxed);
        sh.disp_h.store(info.disp_h, Ordering::Relaxed);
        sh.hdr.store(info.hdr != 0, Ordering::Relaxed);
        sh.on_gpu.store(f.on_gpu(), Ordering::Relaxed);
        rdil_core::log::info("video", &format!("{path}: on the {}", if f.on_gpu() { "GPU" } else { "CPU" }));
        let mut d = Decoder { sh, f, loop_offset: 0.0, run_end: 0.0, frame_dur: info.frame_dur, drop_before: -1.0, frames_out: 0, convert: gpu::Convert::default(), audio_open: false, pcm: Vec::new() };
        d.main();
    }

    fn main(&mut self) {
        let mut eof = false;
        loop {
            let mut seek_to;
            {
                let mut g = self.sh.lock();
                if eof {
                    // played out, no loop: until something changes
                    g = self.sh.cv.wait_while(g, |g| !(g.quit || g.seek_to >= 0.0 || g.want_loop)).unwrap_or_else(|e| e.into_inner());
                }
                if g.quit {
                    break;
                }
                seek_to = g.seek_to;
                g.seek_to = -1.0;
                if seek_to >= 0.0 || g.want_loop {
                    g.ended = false;
                }
            }
            if self.sh.want_cpu.swap(false, Ordering::Relaxed) && self.f.on_gpu() {
                if !self.use_cpu() {
                    break;
                }
                if seek_to < 0.0 {
                    // where the picture is (the clock counts the passes before this one)
                    seek_to = (self.sh.clock.load() - self.loop_offset).max(0.0);
                }
            }
            if seek_to >= 0.0 {
                // At or past the end -- a slider at its right edge -- is the last picture,
                // which starts a frame before it.
                let dur = self.sh.duration.load();
                if dur > 0.0 {
                    seek_to = seek_to.min((dur - self.frame_dur * 1.5).max(0.0));
                }
                self.f.seek(seek_to);
                self.loop_offset = 0.0;
                self.drop_before = seek_to;
                self.run_end = seek_to;
                eof = false;
            }
            let want_audio = self.sh.want_audio.load(Ordering::Relaxed) && self.sh.has_audio.load(Ordering::Relaxed);
            if want_audio && !self.audio_open {
                self.audio_open = self.f.open_audio(AUDIO_RATE);
                if !self.audio_open {
                    // not tried again per packet; unmuting asks anew
                    self.sh.want_audio.store(false, Ordering::Relaxed);
                }
            } else if !want_audio && self.audio_open {
                self.f.close_audio();
                self.audio_open = false;
            }
            match self.f.read() {
                Packet::End | Packet::Error => {
                    // everything still inside the decoder, then round again
                    self.f.send_video(true);
                    self.drain_video();
                    if self.frames_out == 0 {
                        self.sh.set_error("no picture could be decoded");
                        break;
                    }
                    let want_loop = self.sh.lock().want_loop;
                    self.f.flush();
                    if !want_loop {
                        eof = true;
                        let mut g = self.sh.lock();
                        if g.seek_to < 0.0 {
                            g.ended = true;
                        }
                        continue;
                    }
                    eof = false;
                    self.loop_offset += self.run_end;
                    self.run_end = 0.0;
                    // a seek's target belongs to the pass it was made in
                    self.drop_before = -1.0;
                    self.f.seek(-1.0);
                }
                Packet::Video => {
                    if self.f.send_video(false) < 0 && self.f.on_gpu() && self.frames_out == 0 {
                        // the GPU cannot do this one after all: from the start, on the CPU
                        if !self.use_cpu() {
                            break;
                        }
                        self.f.seek(-1.0);
                        continue;
                    }
                    self.drain_video();
                }
                Packet::Audio => {
                    self.f.send_audio();
                    self.drain_audio();
                }
                Packet::Other => {}
            }
        }
    }

    /// The decoder again, the CPU's. False when there is none: the error is said.
    fn use_cpu(&mut self) -> bool {
        self.frames_out = 0;
        self.sh.on_gpu.store(false, Ordering::Relaxed);
        let ok = self.f.use_cpu();
        if !ok {
            self.sh.set_error("no decoder for this video's format");
        }
        ok
    }

    fn wait_for_room(&self) -> bool {
        let g = self.sh.lock();
        let g = self.sh.cv.wait_while(g, |g| !(g.quit || g.seek_to >= 0.0 || g.queue.len() < QUEUE_MAX)).unwrap_or_else(|e| e.into_inner());
        !g.quit && g.seek_to < 0.0
    }

    fn drain_video(&mut self) {
        while let Some(p) = self.f.receive_video() {
            let pts = if p.pts.is_nan() { self.run_end } else { p.pts };
            if p.dur > 0.0 {
                self.frame_dur = p.dur;
            }
            if pts + self.frame_dur > self.run_end {
                self.run_end = pts + self.frame_dur;
            }
            self.frames_out += 1;
            if self.drop_before >= 0.0 {
                if pts + self.frame_dur <= self.drop_before {
                    // on the way from the keyframe to where a seek landed
                    continue;
                }
                self.drop_before = -1.0;
            }
            if !self.wait_for_room() {
                return;
            }
            let (tw, th) = {
                let g = self.sh.lock();
                (g.target_w, g.target_h)
            };
            let (dw, dh) = (self.sh.disp_w.load(Ordering::Relaxed), self.sh.disp_h.load(Ordering::Relaxed));
            let (w, h) = convert::fit_into(dw, dh, tw, th);
            let rotation = self.sh.rotation.load(Ordering::Relaxed);
            let (rgba, gpu) = if p.gpu {
                let Some(picture) = self.convert.picture(&mut self.f, w, h, rotation) else {
                    self.sh.want_cpu.store(true, Ordering::Relaxed);
                    return;
                };
                (Vec::new(), Some(picture))
            } else {
                let Some(rgba) = convert::to_rgba(&mut self.f, w, h, rotation, p.transfer) else { continue };
                (rgba, None)
            };
            let mut g = self.sh.lock();
            if g.seek_to < 0.0 && !g.quit {
                g.queue.push_back(Frame { rgba, gpu, w, h, pts: pts + self.loop_offset });
            }
            drop(g);
            if self.sh.quit.load(Ordering::Relaxed) {
                return;
            }
        }
    }

    fn drain_audio(&mut self) {
        let Some(v) = self.sh.lock().voice_for_decoder.clone() else {
            while self.f.receive_audio(&mut self.pcm).is_some() {}
            return;
        };
        // The ring full holds the decoder here for as long as the sound is ahead, and the
        // voice waits for the picture: not for a seek, nor for a voice that has gone, nor
        // while the picture has nothing queued, which only this thread reading on can
        // change.
        let sh = self.sh.clone();
        let give_up = move || {
            if sh.quit.load(Ordering::Relaxed) || !sh.want_audio.load(Ordering::Relaxed) {
                return true;
            }
            let g = sh.lock();
            g.seek_to >= 0.0 || g.queue.is_empty()
        };
        let mut pcm = std::mem::take(&mut self.pcm);
        while let Some(pts) = self.f.receive_audio(&mut pcm) {
            if pcm.is_empty() || pts.is_nan() {
                continue;
            }
            // from the keyframe up to where a seek landed nothing is heard
            if self.drop_before < 0.0 || pts >= self.drop_before {
                v.write(&pcm, pts + self.loop_offset, &give_up);
            }
        }
        self.pcm = pcm;
    }
}

/// The first frame of `path`, straight RGBA, upright, no larger than the box (never
/// enlarged); decoded on the CPU on the calling thread (DIL's first_frame).
pub fn first_frame(path: &str, box_w: i32, box_h: i32) -> Result<(Vec<u8>, i32, i32), String> {
    let mut f = File::open(path, 1, None)?;
    let info = f.info();
    let mut flushed = false;
    let pic = loop {
        if !flushed {
            match f.read() {
                Packet::Video => {
                    f.send_video(false);
                }
                Packet::Audio | Packet::Other => continue,
                Packet::End | Packet::Error => {
                    flushed = true;
                    f.send_video(true);
                }
            }
        }
        if let Some(p) = f.receive_video() {
            break p;
        }
        if flushed {
            return Err("no picture could be decoded".into());
        }
    };
    let (w, h) = convert::fit_into(info.disp_w, info.disp_h, box_w, box_h);
    let rgba = convert::to_rgba(&mut f, w, h, info.rotation, pic.transfer).ok_or("the picture could not be converted")?;
    Ok((rgba, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sound waits while it is ahead of the picture, and skips when behind.
    #[test]
    fn the_ring_follows_the_clock() {
        let r = Ring::new();
        let tone: Vec<f32> = (0..48000).map(|i| (i % 7) as f32 / 7.0).collect();
        assert!(r.write(&tone, 1.0, &|| true));
        let mut out = vec![1.0f32; 512];
        // the picture at 0.5 s: the sound (at 1.0 s) is early, silence
        r.clock.store(0.5);
        r.pull(&mut out, 256);
        assert!(out.iter().all(|&s| s == 0.0));
        // at 1.0 s: it plays from its start
        r.clock.store(1.0);
        r.pull(&mut out, 256);
        assert_eq!(&out[..14], &tone[..14]);
        // far behind: skipped up to the picture
        r.clock.store(1.2);
        r.pull(&mut out, 1);
        let at = r.read.load(Ordering::Relaxed);
        assert!(at as f64 / 2.0 / 48000.0 >= 0.19, "{at}");
        r.flush();
        r.pull(&mut out, 1);
        assert_eq!(r.read.load(Ordering::Relaxed), r.write.load(Ordering::Relaxed));
    }
}
