//! The audio elements' classes (DIL's dil_audio_objects.h/.cpp): `Audio { }` and
//! `MediaPlayer { }` over a [`Player`], `SoundEffect { }` over a [`Clip`],
//! `AudioRecorder { }` over a [`Recorder`]. controls/audio/*.dil declare them as native
//! objects; every signal is raised on the frame thread.
//!
//! While a player plays (or loads) its position is polled every `notifyInterval` ms, as
//! DIL's dil::every does: a context timer, started and stopped by a post that finds the
//! object by its key (a getter or a Player callback has no context to hand).

#![allow(non_snake_case)]

use crate::{Clip, ClipStatus, Player, PlayerState, PlayerStatus, Recorder, StreamOptions};
use rdil_core::timer::TimerHandle;
use rdil_ui::Cx;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

type Slots<A> = RefCell<Vec<Box<dyn Fn(A)>>>;

fn raise<A: Clone>(s: &Slots<A>, a: A) {
    for f in s.borrow().iter() {
        f(a.clone());
    }
}

/// What a player core reports to its element.
trait Sink {
    fn changed_state(&self) {}
    fn changed_position(&self, _ms: i32) {}
    fn changed_duration(&self, _ms: i32) {}
    fn changed_status(&self) {}
    fn ended(&self) {}
    fn failed(&self, _e: &str) {}
    fn focus_lost(&self, _transient: bool, _duck: bool) {}
    fn focus_gained(&self) {}
}

struct Core {
    p: Player,
    auto_play: Cell<bool>,
    notify_ms: Cell<i32>,
    /// the ticker asked for (the frame-thread post that starts or stops it follows)
    wanted: Cell<bool>,
    /// the ticker's timer and its interval, once started
    tick: Cell<Option<(TimerHandle, i32)>>,
    last_state: Cell<i32>,
    last_pos: Cell<i32>,
    last_dur: Cell<i32>,
    last_status: Cell<i32>,
    key: u64,
    sink: RefCell<Weak<dyn Sink>>,
}

thread_local! {
    static CORES: RefCell<Vec<(u64, Weak<Core>)>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

fn core_of(key: u64) -> Option<Rc<Core>> {
    CORES.with(|c| c.borrow().iter().find(|x| x.0 == key).and_then(|x| x.1.upgrade()))
}

fn state_num(s: PlayerState) -> i32 {
    match s {
        PlayerState::Stopped => 0,
        PlayerState::Playing => 1,
        PlayerState::Paused => 2,
    }
}

fn status_num(s: PlayerStatus) -> i32 {
    match s {
        PlayerStatus::NoMedia => 0,
        PlayerStatus::Loading => 1,
        PlayerStatus::Loaded => 2,
        PlayerStatus::EndOfMedia => 3,
        PlayerStatus::Invalid => 4,
    }
}

impl Core {
    fn new() -> Rc<Core> {
        let key = NEXT.with(|n| {
            let k = n.get();
            n.set(k + 1);
            k
        });
        let none: Weak<dyn Sink> = Weak::<Nothing>::new();
        let c = Rc::new(Core { p: Player::new(), auto_play: Cell::new(false), notify_ms: Cell::new(50), wanted: Cell::new(false), tick: Cell::new(None), last_state: Cell::new(0), last_pos: Cell::new(-1), last_dur: Cell::new(-1), last_status: Cell::new(-1), key, sink: RefCell::new(none) });
        CORES.with(|cs| cs.borrow_mut().push((key, Rc::downgrade(&c))));
        let w = Rc::downgrade(&c);
        c.p.on_loaded(move || {
            if let Some(c) = w.upgrade() {
                c.poll();
                if c.auto_play.get() {
                    c.play();
                }
            }
        });
        let w = Rc::downgrade(&c);
        c.p.on_finished(move || {
            if let Some(c) = w.upgrade() {
                c.poll();
                if let Some(s) = c.sink.borrow().upgrade() {
                    s.ended();
                }
            }
        });
        let w = Rc::downgrade(&c);
        c.p.on_error(move |e| {
            if let Some(c) = w.upgrade() {
                c.poll();
                if let Some(s) = c.sink.borrow().upgrade() {
                    s.failed(e);
                }
            }
        });
        let w = Rc::downgrade(&c);
        c.p.on_focus_lost(move |t, d| {
            if let Some(s) = w.upgrade().and_then(|c| c.sink.borrow().upgrade()) {
                s.focus_lost(t, d);
            }
        });
        let w = Rc::downgrade(&c);
        c.p.on_focus_gained(move || {
            if let Some(s) = w.upgrade().and_then(|c| c.sink.borrow().upgrade()) {
                s.focus_gained();
            }
        });
        c
    }

    /// The position ticker on (or off): started or stopped on the frame thread, with a
    /// context, by a post; asked again before it runs, the post does what is wanted then.
    fn want_tick(&self, on: bool) {
        if on == self.wanted.get() {
            return;
        }
        self.wanted.set(on);
        let key = self.key;
        crate::post(move |cx| {
            let Some(c) = core_of(key) else { return };
            Core::sync_tick(&c, cx);
        });
    }

    /// The timer as wanted: started, stopped, or restarted at a new interval.
    fn sync_tick(c: &Rc<Core>, cx: &mut Cx) {
        let ms = c.notify_ms.get();
        if let Some((h, at)) = c.tick.get()
            && (!c.wanted.get() || at != ms)
        {
            rdil_core::TimerHost::timers(cx).cancel(h);
            c.tick.set(None);
        }
        if c.wanted.get() && c.tick.get().is_none() {
            let w = Rc::downgrade(c);
            let h = rdil_core::timer::every(cx, f64::from(ms), move |_cx| {
                if let Some(c) = w.upgrade() {
                    c.poll();
                }
            });
            c.tick.set(Some((h, ms)));
        }
    }

    fn poll(&self) {
        let state = state_num(self.p.state());
        let status = status_num(self.p.status());
        let dur = self.p.duration_ms() as i32;
        let pos = self.p.position_ms() as i32;
        let live = state == 1 || status == 1;
        self.want_tick(live);
        let Some(s) = self.sink.borrow().upgrade() else { return };
        if status != self.last_status.get() {
            self.last_status.set(status);
            s.changed_status();
        }
        if dur != self.last_dur.get() {
            self.last_dur.set(dur);
            s.changed_duration(dur);
        }
        if state != self.last_state.get() {
            self.last_state.set(state);
            s.changed_state();
        }
        if pos != self.last_pos.get() {
            self.last_pos.set(pos);
            s.changed_position(pos);
        }
    }

    fn set_source(&self, s: &str) {
        if s == self.p.source() {
            return;
        }
        self.p.open(s);
        self.poll();
    }

    fn set_auto_play(&self, on: bool) {
        self.auto_play.set(on);
        if on && self.p.status() == PlayerStatus::Loaded && self.p.state() == PlayerState::Stopped {
            self.play();
        }
    }

    fn set_notify_interval(&self, ms: i32) {
        let ms = ms.max(10);
        if ms == self.notify_ms.get() {
            return;
        }
        self.notify_ms.set(ms);
        if self.wanted.get() {
            // a running ticker restarts at the new interval
            let key = self.key;
            crate::post(move |cx| {
                if let Some(c) = core_of(key) {
                    Core::sync_tick(&c, cx);
                }
            });
        }
    }

    fn play(&self) {
        self.p.play();
        self.poll();
    }
    fn pause(&self) {
        self.p.pause();
        self.poll();
    }
    fn stop(&self) {
        self.p.stop();
        self.poll();
    }
    fn seek(&self, ms: i32) {
        self.p.seek_ms(i64::from(ms));
        self.poll();
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let key = self.key;
        CORES.with(|c| c.borrow_mut().retain(|x| x.0 != key));
        if let Some((h, _)) = self.tick.get() {
            crate::post(move |cx| rdil_core::TimerHost::timers(cx).cancel(h));
        }
    }
}

struct Nothing;
impl Sink for Nothing {}

// ---- Audio { } ----

#[derive(Default)]
struct AudioSignals {
    playing: Slots<bool>,
    position: Slots<i32>,
    duration: Slots<i32>,
    status: Slots<i32>,
    finished: Slots<()>,
    error: Slots<String>,
    focus_lost: Slots<(bool, bool)>,
    focus_gained: Slots<()>,
}

struct AudioInner {
    core: Rc<Core>,
    sig: AudioSignals,
}

impl Sink for AudioInner {
    fn changed_state(&self) {
        raise(&self.sig.playing, self.core.p.state() == PlayerState::Playing);
    }
    fn changed_position(&self, ms: i32) {
        raise(&self.sig.position, ms);
    }
    fn changed_duration(&self, ms: i32) {
        raise(&self.sig.duration, ms);
    }
    fn changed_status(&self) {
        raise(&self.sig.status, status_num(self.core.p.status()));
    }
    fn ended(&self) {
        raise(&self.sig.finished, ());
    }
    fn failed(&self, e: &str) {
        raise(&self.sig.error, e.to_string());
    }
    fn focus_lost(&self, t: bool, d: bool) {
        raise(&self.sig.focus_lost, (t, d));
    }
    fn focus_gained(&self) {
        raise(&self.sig.focus_gained, ());
    }
}

/// The class audio.dil names (`Audio { }`, much as usual).
pub struct AudioObject {
    inner: Rc<AudioInner>,
}

impl Default for AudioObject {
    fn default() -> AudioObject {
        let inner = Rc::new(AudioInner { core: Core::new(), sig: AudioSignals::default() });
        let w: Weak<dyn Sink> = Rc::downgrade(&inner) as Weak<dyn Sink>;
        *inner.core.sink.borrow_mut() = w;
        AudioObject { inner }
    }
}

macro_rules! core_props {
    () => {
        pub fn getSource(&self) -> String {
            self.inner.core.p.source()
        }
        pub fn setSource(&self, _cx: &mut Cx, s: String) {
            self.inner.core.set_source(&s);
        }
        pub fn getAutoPlay(&self) -> bool {
            self.inner.core.auto_play.get()
        }
        pub fn setAutoPlay(&self, _cx: &mut Cx, on: bool) {
            self.inner.core.set_auto_play(on);
        }
        pub fn getVolume(&self) -> f64 {
            f64::from(self.inner.core.p.volume())
        }
        pub fn setVolume(&self, _cx: &mut Cx, v: f64) {
            self.inner.core.p.set_volume(v as f32);
        }
        pub fn getMuted(&self) -> bool {
            self.inner.core.p.muted()
        }
        pub fn setMuted(&self, _cx: &mut Cx, m: bool) {
            self.inner.core.p.set_muted(m);
        }
        pub fn getLoops(&self) -> i32 {
            self.inner.core.p.loops()
        }
        pub fn setLoops(&self, _cx: &mut Cx, n: i32) {
            self.inner.core.p.set_loops(n);
        }
        pub fn getAudioFocus(&self) -> bool {
            self.inner.core.p.request_focus()
        }
        pub fn setAudioFocus(&self, _cx: &mut Cx, on: bool) {
            self.inner.core.p.set_request_focus(on);
        }
        pub fn getNotifyInterval(&self) -> i32 {
            self.inner.core.notify_ms.get()
        }
        pub fn setNotifyInterval(&self, _cx: &mut Cx, ms: i32) {
            self.inner.core.set_notify_interval(ms);
        }
        pub fn getPlaying(&self) -> bool {
            self.inner.core.p.state() == PlayerState::Playing
        }
        pub fn getPosition(&self) -> i32 {
            self.inner.core.p.position_ms() as i32
        }
        pub fn getDuration(&self) -> i32 {
            self.inner.core.p.duration_ms() as i32
        }
        pub fn getErrorString(&self) -> String {
            self.inner.core.p.error()
        }
        pub fn getSeekable(&self) -> bool {
            self.inner.core.p.duration_ms() > 0
        }
        pub fn play(&self, _cx: &mut Cx) {
            self.inner.core.play();
        }
        pub fn pause(&self, _cx: &mut Cx) {
            self.inner.core.pause();
        }
        pub fn stop(&self, _cx: &mut Cx) {
            self.inner.core.stop();
        }
        pub fn seek(&self, _cx: &mut Cx, ms: i32) {
            self.inner.core.seek(ms);
        }
    };
}

impl AudioObject {
    core_props!();

    pub fn getPaused(&self) -> bool {
        self.inner.core.p.state() == PlayerState::Paused
    }
    pub fn getStatus(&self) -> i32 {
        status_num(self.inner.core.p.status())
    }
    pub fn toggle(&self, cx: &mut Cx) {
        if self.getPlaying() { self.pause(cx) } else { self.play(cx) }
    }

    pub fn on_playing_changed(&self, f: Box<dyn Fn(bool)>) {
        self.inner.sig.playing.borrow_mut().push(f);
    }
    pub fn on_position_changed(&self, f: Box<dyn Fn(i32)>) {
        self.inner.sig.position.borrow_mut().push(f);
    }
    pub fn on_duration_changed(&self, f: Box<dyn Fn(i32)>) {
        self.inner.sig.duration.borrow_mut().push(f);
    }
    pub fn on_status_changed(&self, f: Box<dyn Fn(i32)>) {
        self.inner.sig.status.borrow_mut().push(f);
    }
    pub fn on_finished(&self, f: Box<dyn Fn()>) {
        self.inner.sig.finished.borrow_mut().push(Box::new(move |()| f()));
    }
    pub fn on_error_occurred(&self, f: Box<dyn Fn(String)>) {
        self.inner.sig.error.borrow_mut().push(f);
    }
    pub fn on_focus_lost(&self, f: Box<dyn Fn(bool, bool)>) {
        self.inner.sig.focus_lost.borrow_mut().push(Box::new(move |(t, d)| f(t, d)));
    }
    pub fn on_focus_gained(&self, f: Box<dyn Fn()>) {
        self.inner.sig.focus_gained.borrow_mut().push(Box::new(move |()| f()));
    }
}

// ---- MediaPlayer { } ----

#[derive(Default)]
struct MediaSignals {
    playback_state: Slots<()>,
    playing: Slots<()>,
    position: Slots<i32>,
    duration: Slots<i32>,
    media_status: Slots<()>,
    error: Slots<(i32, String)>,
    focus_lost: Slots<(bool, bool)>,
    focus_gained: Slots<()>,
}

struct MediaInner {
    core: Rc<Core>,
    sig: MediaSignals,
    last_media_status: Cell<i32>,
}

impl MediaInner {
    fn media_status(&self) -> i32 {
        let p = &self.core.p;
        match p.status() {
            PlayerStatus::NoMedia => 0,
            PlayerStatus::Loading => 1,
            PlayerStatus::Invalid => 7,
            PlayerStatus::EndOfMedia => 6,
            // Loaded and Buffered follow the state
            PlayerStatus::Loaded => {
                if p.state() == PlayerState::Stopped {
                    2
                } else {
                    5
                }
            }
        }
    }
    fn error_kind(&self) -> i32 {
        let e = self.core.p.error();
        if e.is_empty() {
            0
        } else if e.contains("not a") || e.contains("not in this build") || e.contains("encoding") {
            2
        } else {
            1
        }
    }
    fn media_status_moved(&self) {
        let m = self.media_status();
        if m != self.last_media_status.get() {
            self.last_media_status.set(m);
            raise(&self.sig.media_status, ());
        }
    }
}

impl Sink for MediaInner {
    fn changed_state(&self) {
        raise(&self.sig.playback_state, ());
        raise(&self.sig.playing, ());
        self.media_status_moved();
    }
    fn changed_position(&self, ms: i32) {
        raise(&self.sig.position, ms);
    }
    fn changed_duration(&self, ms: i32) {
        raise(&self.sig.duration, ms);
    }
    fn changed_status(&self) {
        self.media_status_moved();
    }
    fn failed(&self, e: &str) {
        raise(&self.sig.error, (self.error_kind(), e.to_string()));
    }
    fn focus_lost(&self, t: bool, d: bool) {
        raise(&self.sig.focus_lost, (t, d));
    }
    fn focus_gained(&self) {
        raise(&self.sig.focus_gained, ());
    }
}

/// The class media_player.dil names (`MediaPlayer { }`, audio only).
pub struct MediaPlayerObject {
    inner: Rc<MediaInner>,
}

impl Default for MediaPlayerObject {
    fn default() -> MediaPlayerObject {
        let inner = Rc::new(MediaInner { core: Core::new(), sig: MediaSignals::default(), last_media_status: Cell::new(-1) });
        let w: Weak<dyn Sink> = Rc::downgrade(&inner) as Weak<dyn Sink>;
        *inner.core.sink.borrow_mut() = w;
        MediaPlayerObject { inner }
    }
}

impl MediaPlayerObject {
    core_props!();

    pub fn getPlaybackState(&self) -> i32 {
        state_num(self.inner.core.p.state())
    }
    pub fn getMediaStatus(&self) -> i32 {
        self.inner.media_status()
    }
    pub fn getError(&self) -> i32 {
        self.inner.error_kind()
    }
    pub fn getHasAudio(&self) -> bool {
        matches!(self.inner.core.p.status(), PlayerStatus::Loaded | PlayerStatus::EndOfMedia)
    }
    pub fn getHasVideo(&self) -> bool {
        false
    }
    pub fn setPosition(&self, cx: &mut Cx, ms: i32) {
        self.seek(cx, ms);
    }

    pub fn on_playback_state_changed(&self, f: Box<dyn Fn()>) {
        self.inner.sig.playback_state.borrow_mut().push(Box::new(move |()| f()));
    }
    pub fn on_playing_changed(&self, f: Box<dyn Fn()>) {
        self.inner.sig.playing.borrow_mut().push(Box::new(move |()| f()));
    }
    pub fn on_position_changed(&self, f: Box<dyn Fn(i32)>) {
        self.inner.sig.position.borrow_mut().push(f);
    }
    pub fn on_duration_changed(&self, f: Box<dyn Fn(i32)>) {
        self.inner.sig.duration.borrow_mut().push(f);
    }
    pub fn on_media_status_changed(&self, f: Box<dyn Fn()>) {
        self.inner.sig.media_status.borrow_mut().push(Box::new(move |()| f()));
    }
    pub fn on_error_occurred(&self, f: Box<dyn Fn(i32, String)>) {
        self.inner.sig.error.borrow_mut().push(Box::new(move |(k, e)| f(k, e)));
    }
    pub fn on_focus_lost(&self, f: Box<dyn Fn(bool, bool)>) {
        self.inner.sig.focus_lost.borrow_mut().push(Box::new(move |(t, d)| f(t, d)));
    }
    pub fn on_focus_gained(&self, f: Box<dyn Fn()>) {
        self.inner.sig.focus_gained.borrow_mut().push(Box::new(move |()| f()));
    }
}

// ---- SoundEffect { } ----

#[derive(Default)]
struct EffectSignals {
    playing: Slots<()>,
    status: Slots<()>,
    loaded: Slots<()>,
}

struct EffectInner {
    clip: Clip,
    volume: Cell<f32>,
    muted: Cell<bool>,
    loops: Cell<i32>,
    was_playing: Cell<bool>,
    was_loaded: Cell<bool>,
    sig: EffectSignals,
}

impl EffectInner {
    fn gain(&self) -> f32 {
        if self.muted.get() { 0.0 } else { self.volume.get() }
    }
}

/// The class sound_effect.dil names (`SoundEffect { }`).
pub struct SoundEffectObject {
    inner: Rc<EffectInner>,
}

/// SoundEffect.Infinite.
pub const INFINITE: i32 = -2;

impl Default for SoundEffectObject {
    fn default() -> SoundEffectObject {
        let inner = Rc::new(EffectInner { clip: Clip::new(), volume: Cell::new(1.0), muted: Cell::new(false), loops: Cell::new(1), was_playing: Cell::new(false), was_loaded: Cell::new(false), sig: EffectSignals::default() });
        let w = Rc::downgrade(&inner);
        inner.clip.on_status(move || {
            let Some(i) = w.upgrade() else { return };
            raise(&i.sig.status, ());
            let loaded = i.clip.status() == ClipStatus::Ready;
            if loaded != i.was_loaded.get() {
                i.was_loaded.set(loaded);
                raise(&i.sig.loaded, ());
            }
        });
        let w = Rc::downgrade(&inner);
        inner.clip.on_started(move || {
            if let Some(i) = w.upgrade()
                && !i.was_playing.get()
            {
                i.was_playing.set(true);
                raise(&i.sig.playing, ());
            }
        });
        let w = Rc::downgrade(&inner);
        inner.clip.on_stopped(move || {
            if let Some(i) = w.upgrade()
                && i.was_playing.get()
            {
                i.was_playing.set(false);
                raise(&i.sig.playing, ());
            }
        });
        SoundEffectObject { inner }
    }
}

impl SoundEffectObject {
    pub fn getSource(&self) -> String {
        self.inner.clip.source()
    }
    pub fn setSource(&self, _cx: &mut Cx, s: String) {
        if s != self.inner.clip.source() {
            self.inner.clip.load(&s);
        }
    }
    pub fn getVolume(&self) -> f64 {
        f64::from(self.inner.volume.get())
    }
    pub fn setVolume(&self, _cx: &mut Cx, v: f64) {
        self.inner.volume.set(v.clamp(0.0, 1.0) as f32);
        self.inner.clip.set_gain(self.inner.gain());
    }
    pub fn getMuted(&self) -> bool {
        self.inner.muted.get()
    }
    pub fn setMuted(&self, _cx: &mut Cx, m: bool) {
        self.inner.muted.set(m);
        self.inner.clip.set_gain(self.inner.gain());
    }
    pub fn getLoops(&self) -> i32 {
        self.inner.loops.get()
    }
    pub fn setLoops(&self, _cx: &mut Cx, n: i32) {
        self.inner.loops.set(if n == 0 { 1 } else { n });
    }
    pub fn getPlaying(&self) -> bool {
        self.inner.clip.playing()
    }
    pub fn getStatus(&self) -> i32 {
        match self.inner.clip.status() {
            ClipStatus::Null => 0,
            ClipStatus::Loading => 1,
            ClipStatus::Ready => 2,
            ClipStatus::Error => 3,
        }
    }
    pub fn getLoaded(&self) -> bool {
        self.inner.clip.status() == ClipStatus::Ready
    }
    pub fn isLoaded(&self) -> bool {
        self.getLoaded()
    }
    pub fn getErrorString(&self) -> String {
        self.inner.clip.error()
    }
    pub fn play(&self, _cx: &mut Cx) {
        let l = self.inner.loops.get();
        let loops = if l == INFINITE || l < 0 { -1 } else { l };
        // on_started says playingChanged
        self.inner.clip.play(self.inner.gain(), loops);
    }
    pub fn stop(&self, _cx: &mut Cx) {
        self.inner.clip.stop();
    }
    pub fn on_playing_changed(&self, f: Box<dyn Fn()>) {
        self.inner.sig.playing.borrow_mut().push(Box::new(move |()| f()));
    }
    pub fn on_status_changed(&self, f: Box<dyn Fn()>) {
        self.inner.sig.status.borrow_mut().push(Box::new(move |()| f()));
    }
    pub fn on_loaded_changed(&self, f: Box<dyn Fn()>) {
        self.inner.sig.loaded.borrow_mut().push(Box::new(move |()| f()));
    }
}

// ---- AudioRecorder { } ----

#[derive(Default)]
struct RecorderSignals {
    state: Slots<()>,
    duration: Slots<i32>,
    error: Slots<String>,
}

struct RecorderInner {
    rec: RefCell<Recorder>,
    output: RefCell<String>,
    actual: RefCell<String>,
    error: RefCell<String>,
    rate: Cell<i32>,
    channels: Cell<i32>,
    level: Cell<f32>,
    tick: Cell<Option<TimerHandle>>,
    last_dur: Cell<i32>,
    sig: RecorderSignals,
}

/// The class audio_recorder.dil names (`AudioRecorder { }`; needs `record`).
pub struct AudioRecorderObject {
    inner: Rc<RecorderInner>,
}

impl Default for AudioRecorderObject {
    fn default() -> AudioRecorderObject {
        AudioRecorderObject { inner: Rc::new(RecorderInner { rec: RefCell::new(Recorder::new()), output: RefCell::new("recording.wav".into()), actual: RefCell::new(String::new()), error: RefCell::new(String::new()), rate: Cell::new(0), channels: Cell::new(1), level: Cell::new(0.0), tick: Cell::new(None), last_dur: Cell::new(-1), sig: RecorderSignals::default() }) }
    }
}

impl AudioRecorderObject {
    pub fn getOutputLocation(&self) -> String {
        self.inner.output.borrow().clone()
    }
    pub fn setOutputLocation(&self, _cx: &mut Cx, s: String) {
        *self.inner.output.borrow_mut() = s;
    }
    pub fn getActualLocation(&self) -> String {
        self.inner.actual.borrow().clone()
    }
    pub fn getSampleRate(&self) -> i32 {
        self.inner.rate.get()
    }
    pub fn setSampleRate(&self, _cx: &mut Cx, r: i32) {
        self.inner.rate.set(r.max(0));
    }
    pub fn getChannelCount(&self) -> i32 {
        self.inner.channels.get()
    }
    pub fn setChannelCount(&self, _cx: &mut Cx, c: i32) {
        self.inner.channels.set(if c == 2 { 2 } else { 1 });
    }
    pub fn getRecorderState(&self) -> i32 {
        i32::from(self.inner.rec.borrow().recording())
    }
    pub fn getRecording(&self) -> bool {
        self.inner.rec.borrow().recording()
    }
    pub fn getDuration(&self) -> i32 {
        self.inner.rec.borrow().duration_ms() as i32
    }
    pub fn getLevel(&self) -> f64 {
        f64::from(self.inner.level.get())
    }
    pub fn getErrorString(&self) -> String {
        self.inner.error.borrow().clone()
    }

    pub fn record(&self, cx: &mut Cx) {
        if self.getRecording() {
            return;
        }
        let mut path = rdil_ui::pictures::local_path(&self.inner.output.borrow());
        let b = path.as_bytes();
        let absolute = !b.is_empty() && (b[0] == b'/' || b[0] == b'\\' || (b.len() > 1 && b[1] == b':'));
        if !absolute {
            path = format!("{}/{path}", rdil_ui::screen::platform::files_dir(cx));
        }
        self.inner.error.borrow_mut().clear();
        let o = StreamOptions { sample_rate: self.inner.rate.get(), channels: self.inner.channels.get(), ..Default::default() };
        let mut started = (false, String::new());
        self.inner.rec.borrow_mut().start(cx, &path, &o, |ok, e| started = (ok, e.to_string()));
        if !started.0 {
            *self.inner.error.borrow_mut() = started.1.clone();
            raise(&self.inner.sig.error, started.1);
            return;
        }
        *self.inner.actual.borrow_mut() = path;
        self.inner.last_dur.set(-1);
        let w = Rc::downgrade(&self.inner);
        let h = rdil_core::timer::every(cx, 50.0, move |_cx| {
            let Some(i) = w.upgrade() else { return };
            i.level.set(i.rec.borrow().take_peak());
            let d = i.rec.borrow().duration_ms() as i32;
            if d != i.last_dur.get() {
                i.last_dur.set(d);
                raise(&i.sig.duration, d);
            }
        });
        self.inner.tick.set(Some(h));
        raise(&self.inner.sig.state, ());
    }

    pub fn stop(&self, cx: &mut Cx) {
        let was = self.getRecording();
        self.inner.rec.borrow_mut().stop();
        if let Some(h) = self.inner.tick.take() {
            rdil_core::TimerHost::timers(cx).cancel(h);
        }
        self.inner.level.set(0.0);
        if !was {
            return;
        }
        let d = self.getDuration();
        if d != self.inner.last_dur.get() {
            self.inner.last_dur.set(d);
            raise(&self.inner.sig.duration, d);
        }
        raise(&self.inner.sig.state, ());
    }

    pub fn on_recorder_state_changed(&self, f: Box<dyn Fn()>) {
        self.inner.sig.state.borrow_mut().push(Box::new(move |()| f()));
    }
    pub fn on_duration_changed(&self, f: Box<dyn Fn(i32)>) {
        self.inner.sig.duration.borrow_mut().push(f);
    }
    pub fn on_error_occurred(&self, f: Box<dyn Fn(String)>) {
        self.inner.sig.error.borrow_mut().push(f);
    }
}
