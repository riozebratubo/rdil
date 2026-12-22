//! The mixer (DIL's dil_audio_mix.cpp): one shared output any number of voices play
//! through, each with its own gain (ramped, so nothing clicks), pause and rate (a voice at
//! another rate is resampled). The control side sends commands down a bounded queue the
//! audio thread drains at each callback (no lock it could wait on, no allocation there);
//! voices that end go back up another, are dropped on the frame thread, and their
//! `on_end`s run there (the drain is a frame task: install()).

use crate::dsp::Resampler;
use crate::{Granted, Out, StreamOptions, clamp_sample, held};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// Something the mixer plays: pull() runs on the audio thread and fills up to `frames`
/// interleaved frames at the voice's own rate and channels, returning how many it wrote
/// (fewer is its end). A voice with nothing yet that has not ended writes silence.
pub trait Voice: Send {
    fn sample_rate(&self) -> i32;
    fn channels(&self) -> i32;
    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize;
}

pub type VoiceId = u32;

const SLOTS: usize = 64;
/// frames mixed at a time
const BLOCK: usize = 512;
/// samples a gain change ramps over (10 ms at 48 kHz)
const RAMP_MAX: usize = 480;

struct Live {
    v: Box<dyn Voice>,
    id: VoiceId,
    vrate: i32,
    vch: usize,
    /// where the ramp is
    gain: f32,
    /// what was asked
    target: f32,
    paused: bool,
    stopping: bool,
    /// the voice said so
    ended: bool,
    /// the device rate the resampler was set up for
    rs_rate: i32,
    rs: Resampler,
    vbuf: Vec<f32>,
}

enum Cmd {
    Add(Box<Live>),
    Gain(VoiceId, f32),
    Pause(VoiceId, bool),
    Stop(VoiceId),
    Master(f32),
}

/// The audio thread's side: kept across a reopen, so playing voices carry on.
struct AudioSide {
    live: Vec<Option<Box<Live>>>,
    cmds: Receiver<Cmd>,
    retired: SyncSender<Box<Live>>,
    master: f32,
    dev: Vec<f32>,
    retired_any: bool,
}

/// The frame thread's side.
struct Control {
    cmds: SyncSender<Cmd>,
    retired: Receiver<Box<Live>>,
    /// each voice's on_end, held on the frame thread by number (0: none)
    entries: Vec<(VoiceId, u64)>,
    next_id: VoiceId,
    out: Out,
    error: String,
    options: StreamOptions,
    idle_ms: i32,
    keep_open: bool,
    /// moves to cancel an idle close on its way
    idle_gen: u64,
    offline: bool,
    off_rate: i32,
    off_ch: i32,
    master: f32,
}

struct Mixer {
    audio: Mutex<AudioSide>,
    control: Mutex<Control>,
    /// an idle close came due (set by the timer thread, done by the drain)
    idle_due: std::sync::atomic::AtomicU64,
}

fn mixer() -> &'static Mixer {
    static M: OnceLock<Mixer> = OnceLock::new();
    M.get_or_init(|| {
        let (ct, cr) = sync_channel(1024);
        let (rt, rr) = sync_channel(1024);
        Mixer {
            audio: Mutex::new(AudioSide { live: (0..SLOTS).map(|_| None).collect(), cmds: cr, retired: rt, master: 1.0, dev: vec![0.0; BLOCK * 8], retired_any: false }),
            control: Mutex::new(Control { cmds: ct, retired: rr, entries: Vec::new(), next_id: 0, out: Out::default(), error: String::new(), options: StreamOptions::default(), idle_ms: 5000, keep_open: false, idle_gen: 0, offline: false, off_rate: 48000, off_ch: 2, master: 1.0 }),
            idle_due: std::sync::atomic::AtomicU64::new(0),
        }
    })
}

fn control() -> MutexGuard<'static, Control> {
    mixer().control.lock().unwrap_or_else(|e| e.into_inner())
}

fn audio() -> MutexGuard<'static, AudioSide> {
    mixer().audio.lock().unwrap_or_else(|e| e.into_inner())
}

impl AudioSide {
    fn retire(&mut self, i: usize) {
        if let Some(l) = self.live[i].take() {
            // the queue is as deep as the slots: it does not fill
            let _ = self.retired.try_send(l);
            self.retired_any = true;
        }
    }

    fn apply(&mut self, c: Cmd) {
        match c {
            Cmd::Add(mut l) => match self.live.iter().position(Option::is_none) {
                Some(i) => self.live[i] = Some(l),
                None => {
                    // no room: retired at once
                    l.ended = true;
                    let _ = self.retired.try_send(l);
                    self.retired_any = true;
                }
            },
            Cmd::Master(m) => self.master = m,
            Cmd::Gain(id, g) => {
                if let Some(l) = self.live.iter_mut().flatten().find(|l| l.id == id) {
                    l.target = g;
                }
            }
            Cmd::Pause(id, p) => {
                if let Some(l) = self.live.iter_mut().flatten().find(|l| l.id == id) {
                    l.paused = p;
                }
            }
            Cmd::Stop(id) => {
                if let Some(l) = self.live.iter_mut().flatten().find(|l| l.id == id) {
                    l.stopping = true;
                }
            }
        }
    }

    fn mix_block(&mut self, out: &mut [f32], frames: usize, dch: usize, rate: i32) {
        for i in 0..SLOTS {
            let Some(l) = self.live[i].as_deref_mut() else { continue };
            let goal = if l.paused || l.stopping { 0.0 } else { l.target };
            if l.gain == 0.0 && goal == 0.0 && !l.ended && (l.paused || l.stopping) {
                if l.stopping {
                    self.retire(i);
                }
                continue;
            }
            let vch = l.vch;
            let got = {
                let Live { v, ended, vbuf, rs, rs_rate, vrate, .. } = l;
                let mut pull = |o: &mut [f32], n: usize| -> usize {
                    if *ended {
                        return 0;
                    }
                    let g = v.pull(o, n);
                    if g < n {
                        *ended = true;
                    }
                    g
                };
                if *vrate == rate {
                    pull(&mut vbuf[..frames * vch], frames)
                } else {
                    if *rs_rate != rate {
                        rs.setup(*vrate, rate, vch);
                        *rs_rate = rate;
                    }
                    rs.process(vbuf, frames, &mut pull)
                }
            };
            let ramp = frames.min(RAMP_MAX);
            let step = (goal - l.gain) / ramp.max(1) as f32;
            let mut g = l.gain;
            for f in 0..got {
                if f < ramp {
                    g += step;
                } else {
                    g = goal;
                }
                let v = &l.vbuf[f * vch..];
                let a = v[0] * g;
                let b = if vch > 1 { v[1] } else { v[0] } * g;
                if dch == 1 {
                    out[f] += 0.5 * (a + b);
                } else {
                    out[f * dch] += a;
                    out[f * dch + 1] += b;
                }
            }
            l.gain = if got >= ramp { goal } else { g };
            if got < frames || (l.stopping && l.gain == 0.0) {
                l.ended = true;
                self.retire(i);
            }
        }
    }

    /// The device's callback: commands, then every voice, then the master gain.
    fn render(&mut self, out: &mut [f32], frames: usize, channels: usize, rate: i32) {
        self.retired_any = false;
        while let Ok(c) = self.cmds.try_recv() {
            self.apply(c);
        }
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(BLOCK);
            let dst_at = done * channels;
            out[dst_at..dst_at + n * channels].fill(0.0);
            let mch = channels.min(2);
            let m = self.master;
            if channels > 2 {
                let mut two = std::mem::take(&mut self.dev);
                two[..n * 2].fill(0.0);
                self.mix_block(&mut two, n, 2, rate);
                for f in 0..n {
                    out[dst_at + f * channels] = clamp_sample(two[f * 2] * m);
                    out[dst_at + f * channels + 1] = clamp_sample(two[f * 2 + 1] * m);
                }
                self.dev = two;
            } else {
                self.mix_block(&mut out[dst_at..dst_at + n * channels], n, mch, rate);
                for x in &mut out[dst_at..dst_at + n * channels] {
                    *x = clamp_sample(*x * m);
                }
            }
            done += n;
        }
        if self.retired_any {
            crate::wake_host();
        }
    }
}

/// The frame task: voices that ended dropped, their on_ends run, the idle close done.
pub(crate) fn drain() {
    let due = mixer().idle_due.swap(0, std::sync::atomic::Ordering::AcqRel);
    let mut ends = Vec::new();
    {
        let mut c = control();
        if due != 0 && due == c.idle_gen {
            close_now(&mut c);
        }
        let mut any = false;
        while let Ok(l) = c.retired.try_recv() {
            any = true;
            if let Some(i) = c.entries.iter().position(|e| e.0 == l.id) {
                let (_, h) = c.entries.remove(i);
                if h != 0 {
                    ends.push(h);
                }
            }
            // the voice goes here, on the frame thread
            drop(l);
        }
        if any && c.entries.is_empty() {
            schedule_idle_close(&mut c);
        }
    }
    for h in ends {
        held::run(h);
    }
}

fn close_now(c: &mut Control) {
    if !c.entries.is_empty() || c.keep_open {
        return;
    }
    c.out.close();
    for s in &mut audio().live {
        *s = None;
    }
}

fn schedule_idle_close(c: &mut Control) {
    c.idle_gen += 1;
    if c.offline || c.keep_open || !c.out.valid() {
        return;
    }
    let (generation, ms) = (c.idle_gen, c.idle_ms.max(0) as u64);
    let _ = std::thread::Builder::new().name("rdil-audio-idle".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        mixer().idle_due.store(generation, std::sync::atomic::Ordering::Release);
        crate::wake_host();
    });
}

fn ensure_open(c: &mut Control) -> bool {
    // an idle close on its way is called off
    c.idle_gen += 1;
    if c.offline || c.out.valid() {
        return true;
    }
    let out = Out::open(
        &c.options,
        Box::new(|out: &mut [f32], frames: usize, channels: usize| {
            let rate = crate::callback_rate();
            audio().render(out, frames, channels, rate);
        }),
    );
    if !out.valid() {
        c.error = out.error();
        return false;
    }
    c.out = out;
    c.error.clear();
    true
}

/// Starts `v` (opening the shared output if it is not open). `on_end` runs on the frame
/// thread once, when the voice ends by itself or is stopped. 0 when the output could not
/// be opened (error() says why).
pub fn play(v: Box<dyn Voice>, gain: f32, on_end: Option<Box<dyn FnOnce()>>) -> VoiceId {
    if v.channels() < 1 || v.sample_rate() < 1 {
        return 0;
    }
    let mut c = control();
    if !ensure_open(&mut c) {
        return 0;
    }
    c.next_id = c.next_id.wrapping_add(1);
    if c.next_id == 0 {
        c.next_id = 1;
    }
    let id = c.next_id;
    let vch_all = v.channels() as usize;
    let vrate = v.sample_rate();
    // more than two channels: pulled as they are, the first two heard
    let vch = if vch_all > 2 { vch_all } else { vch_all.min(2) };
    let mut l = Box::new(Live { v, id, vrate, vch, gain, target: gain, paused: false, stopping: false, ended: false, rs_rate: 0, rs: Resampler::default(), vbuf: vec![0.0; BLOCK * vch_all.max(2)] });
    let rate = if c.offline { c.off_rate } else { c.out.granted().sample_rate };
    if rate > 0 && rate != l.vrate {
        l.rs.setup(l.vrate, rate, l.vch);
        l.rs_rate = rate;
    }
    if c.cmds.try_send(Cmd::Add(l)).is_err() {
        c.error = "the audio thread is not taking commands".into();
        return 0;
    }
    let h = on_end.map_or(0, held::keep);
    c.entries.push((id, h));
    id
}

fn send_for(id: VoiceId, cmd: Cmd) {
    let c = control();
    if c.entries.iter().any(|e| e.0 == id) {
        let _ = c.cmds.try_send(cmd);
    }
}

/// Gain changes ramp over one buffer.
pub fn set_gain(id: VoiceId, gain: f32) {
    send_for(id, Cmd::Gain(id, gain.max(0.0)));
}

pub fn set_paused(id: VoiceId, paused: bool) {
    send_for(id, Cmd::Pause(id, paused));
}

/// Fades out over a few milliseconds, then drops it.
pub fn stop(id: VoiceId) {
    send_for(id, Cmd::Stop(id));
}

pub fn active(id: VoiceId) -> bool {
    id != 0 && control().entries.iter().any(|e| e.0 == id)
}

/// Over every voice.
pub fn set_master_gain(gain: f32) {
    let mut c = control();
    c.master = gain;
    if c.offline || c.out.valid() {
        let _ = c.cmds.try_send(Cmd::Master(gain));
    } else {
        // no audio thread to race with
        audio().master = gain;
    }
}

pub fn master_gain() -> f32 {
    control().master
}

/// The shared stream's numbers (0s while it is closed).
pub fn granted() -> Granted {
    let c = control();
    if c.offline {
        return Granted { sample_rate: c.off_rate, channels: c.off_ch, buffer_frames: BLOCK as i32, latency_ms: 0.0 };
    }
    c.out.granted()
}

pub fn error() -> String {
    control().error.clone()
}

pub fn underruns() -> u64 {
    control().out.underruns()
}

/// The shared stream closes this long after the last voice ends (5000 ms by default).
pub fn set_idle_close_ms(ms: i32) {
    control().idle_ms = ms.max(0);
}

/// Open from the first voice on, for the lowest first-sound latency.
pub fn set_keep_open(on: bool) {
    let mut c = control();
    c.keep_open = on;
    if on {
        c.idle_gen += 1;
    } else if c.entries.is_empty() {
        schedule_idle_close(&mut c);
    }
}

pub fn options() -> StreamOptions {
    control().options
}

/// What the stream asks for: an open one is reopened at once (voices carry on).
pub fn set_options(options: StreamOptions) {
    let mut c = control();
    let same = options == c.options;
    c.options = options;
    if same || c.offline || !c.out.valid() {
        return;
    }
    c.out.close();
    ensure_open(&mut c);
}

/// For tests: the mixer renders into a buffer instead of a device.
pub fn use_offline(rate: i32, channels: i32) {
    let mut c = control();
    c.out.close();
    c.offline = true;
    c.off_rate = rate;
    c.off_ch = channels;
}

/// Back to the device: the next play() opens it.
pub fn use_device() {
    control().offline = false;
}

/// `frames` frames at the offline rate and channels.
pub fn render_offline(out: &mut [f32], frames: usize) {
    let (rate, ch) = {
        let c = control();
        (c.off_rate, c.off_ch as usize)
    };
    crate::set_callback_rate(rate);
    audio().render(out, frames, ch, rate);
    crate::set_callback_rate(0);
}

/// For tests: voices that ended, handled now (what the frame task does).
pub fn drain_now() {
    drain();
}
