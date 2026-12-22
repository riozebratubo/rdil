//! rdil-nowplaying: what the system says is playing: the media session the taskbar's media
//! flyout, the lock screen or the menu bar's Now Playing shows, whichever program owns it
//! (DIL's dil/nowplaying; the app's NOW_PLAYING, the facade's `now_playing` feature).
//!
//! ```ignore
//! rdil_nowplaying::start(cx, Options { artwork: true, ..Default::default() }, |cx, s| {
//!     label = if s.valid { format!("{} - {}", s.title, s.artist) } else { String::new() };
//! });
//! rdil_nowplaying::send(Command::Next);
//! ```
//!
//! on_change runs on the frame thread whenever anything moved but the position going on
//! by itself (a new track, play to pause, a cover that arrived, a seek); a caller that
//! shows the position reads live_position() of the latest snapshot when it draws. A field
//! the system does not report is empty, or -1.
//!
//! - Windows: the Global System Media Transport Controls (rdil-sys's media_session.rs),
//!   event-driven with a slow re-read beneath; every session counted.
//! - Linux: MPRIS over the session bus (rdil-dbus): the first player that is playing,
//!   else the first that has a track; PropertiesChanged wakes it, a re-read beneath.
//! - macOS: the private MediaRemote framework, polled (DIL's; macOS 15.4 and later refuse it
//!   to programs Apple has not entitled, so there the reading stays not valid).
//! - Android, iOS: available() is false.
//!
//! One watcher per process. start/stop/set_options/send from the frame thread.

// the shared half is the backends': unused where there is none
#![cfg_attr(not(any(windows, target_os = "macos", all(target_os = "linux", not(target_os = "android")))), allow(dead_code))]

use rdil_core::post::Poster;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

/// What the session says it will accept (Windows only: see Snapshot::controls_known).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    pub play: bool,
    pub pause: bool,
    pub play_pause: bool,
    pub stop: bool,
    pub next: bool,
    pub previous: bool,
    pub seek: bool,
    pub shuffle: bool,
    pub repeat: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// false: nothing holds a media session at all
    pub valid: bool,
    /// playing | paused | stopped | changing; "" unknown
    pub status: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub subtitle: String,
    /// comma-joined
    pub genres: String,
    /// the owning program (an AUMID, a bus name, a bundle id)
    pub app_id: String,
    /// music | video | image; "" unknown
    pub kind: String,
    pub track_number: i32,
    pub track_count: i32,
    /// 1, 0, -1 unknown
    pub shuffle: i32,
    /// none | track | list; "" unknown
    pub repeat: String,
    /// 1, 1.5...; -1 unknown
    pub rate: f64,
    /// seconds; -1 unreported. `position` was true at `position_at` and moves on from
    /// there while `advancing`.
    pub position: f64,
    pub duration: f64,
    pub position_at: Instant,
    pub advancing: bool,
    /// false leaves `controls` meaning nothing: a system that cannot say is not one
    /// that refuses
    pub controls_known: bool,
    pub controls: Controls,
    /// the cover as the player handed it over (PNG or JPEG); empty when none, not asked
    /// for (Options::artwork), or unreadable
    pub artwork: Vec<u8>,
    pub artwork_mime: String,
    /// sessions held at all, the current one included; -1 when it cannot count
    pub sessions: i32,
}

impl Default for Snapshot {
    fn default() -> Snapshot {
        Snapshot {
            valid: false,
            status: String::new(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            album_artist: String::new(),
            subtitle: String::new(),
            genres: String::new(),
            app_id: String::new(),
            kind: String::new(),
            track_number: -1,
            track_count: -1,
            shuffle: -1,
            repeat: String::new(),
            rate: -1.0,
            position: -1.0,
            duration: -1.0,
            position_at: Instant::now(),
            advancing: false,
            controls_known: false,
            controls: Controls::default(),
            artwork: Vec::new(),
            artwork_mime: String::new(),
            sessions: -1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// read the cover (an extra round trip per track)
    pub artwork: bool,
    /// the re-read beneath the events, 500 at least
    pub resync_ms: u32,
}

impl Default for Options {
    fn default() -> Options {
        Options { artwork: false, resync_ms: 2000 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
}

// ---- the shared half (dil_nowplaying.cpp) ----

struct Shared {
    opts: Options,
    snap: Snapshot,
    /// a reading has been published since start()
    have: bool,
    generation: u64,
    running: bool,
    poster: Option<Poster<Cx>>,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

type OnChange = Box<dyn FnMut(&mut Cx, &Snapshot)>;

thread_local! {
    /// The frame thread's callback.
    static ON_CHANGE: RefCell<Option<OnChange>> = const { RefCell::new(None) };
}

fn shared() -> MutexGuard<'static, Option<Shared>> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut g = shared();
    let s = g.get_or_insert_with(|| Shared { opts: Options::default(), snap: Snapshot::default(), have: false, generation: 0, running: false, poster: None });
    f(s)
}

/// A seek is a jump past this many seconds from where the position would be.
const SEEK_SLACK: f64 = 2.5;

fn differs(a: &Snapshot, b: &Snapshot) -> bool {
    a.valid != b.valid
        || a.status != b.status
        || a.title != b.title
        || a.artist != b.artist
        || a.album != b.album
        || a.album_artist != b.album_artist
        || a.subtitle != b.subtitle
        || a.genres != b.genres
        || a.app_id != b.app_id
        || a.kind != b.kind
        || a.track_number != b.track_number
        || a.track_count != b.track_count
        || a.shuffle != b.shuffle
        || a.repeat != b.repeat
        || a.rate != b.rate
        || a.duration != b.duration
        || a.advancing != b.advancing
        || a.sessions != b.sessions
        || a.controls_known != b.controls_known
        || a.controls != b.controls
        || a.artwork != b.artwork
        || a.artwork_mime != b.artwork_mime
}

/// Whether `now` is a change worth telling after `was` (the position going on by itself
/// is not).
fn changed(was: &Snapshot, now: &Snapshot) -> bool {
    let jumped = if now.advancing && was.advancing && now.position >= 0.0 && was.position >= 0.0 {
        let secs = now.position_at.saturating_duration_since(was.position_at).as_secs_f64();
        let mut expect = was.position + secs * if was.rate > 0.0 { was.rate } else { 1.0 };
        if was.duration >= 0.0 && expect > was.duration {
            expect = was.duration;
        }
        (now.position - expect).abs() > SEEK_SLACK
    } else {
        now.position != was.position
    };
    differs(now, was) || jumped
}

/// A backend's reading: kept, and the frame thread told when it changed.
fn publish(s: Snapshot) {
    let (post, generation) = {
        let mut g = shared();
        let Some(sh) = g.as_mut() else { return };
        if !sh.running {
            return;
        }
        let tell = !sh.have || changed(&sh.snap, &s);
        sh.snap = s;
        sh.have = true;
        (tell.then(|| sh.poster.clone()).flatten(), sh.generation)
    };
    if let Some(p) = post {
        p.post(move |cx| {
            let snap = {
                let g = shared();
                match g.as_ref() {
                    Some(sh) if sh.generation == generation && sh.running => sh.snap.clone(),
                    _ => return,
                }
            };
            // taken out while it runs: it may call start() or stop()
            let cb = ON_CHANGE.with(|c| c.borrow_mut().take());
            if let Some(mut cb) = cb {
                cb(cx, &snap);
                ON_CHANGE.with(|c| {
                    let mut slot = c.borrow_mut();
                    if slot.is_none() && with(|sh| sh.generation == generation && sh.running) {
                        *slot = Some(cb);
                    }
                });
            }
        });
    }
}

fn options() -> Options {
    with(|s| s.opts)
}

/// The last reading (valid = false before the first).
pub fn current() -> Snapshot {
    with(|s| s.snap.clone())
}

fn same_track(a: &Snapshot, b: &Snapshot) -> bool {
    a.valid && b.valid && a.title == b.title && a.artist == b.artist && a.album == b.album && a.app_id == b.app_id
}

/// The cover of the last reading when it is the same track (no second round trip).
fn artwork_kept(s: &Snapshot) -> Option<(Vec<u8>, String)> {
    let was = current();
    (same_track(&was, s) && !was.artwork.is_empty()).then(|| (was.artwork, was.artwork_mime))
}

/// Whether this system has a media session to read at all.
pub fn available() -> bool {
    backend::available()
}

/// Starts watching; on_change runs once soon with the first reading. False when it
/// cannot (available() is false). Calling it again replaces the callback and options.
pub fn start(cx: &mut Cx, options: Options, on_change: impl FnMut(&mut Cx, &Snapshot) + 'static) -> bool {
    let fixed = Options { resync_ms: options.resync_ms.max(500), ..options };
    let poster = rdil_core::PostHost::posted(cx).poster();
    ON_CHANGE.with(|c| *c.borrow_mut() = Some(Box::new(on_change)));
    let was = with(|s| {
        let was = s.running;
        s.opts = fixed;
        s.generation += 1;
        s.running = true;
        s.have = false;
        s.poster = Some(poster);
        was
    });
    if was {
        backend::wake();
        return true;
    }
    if !backend::start() {
        with(|s| s.running = false);
        ON_CHANGE.with(|c| *c.borrow_mut() = None);
        return false;
    }
    true
}

pub fn set_options(options: Options) {
    with(|s| s.opts = Options { resync_ms: options.resync_ms.max(500), ..options });
    backend::wake();
}

/// Stops watching; on_change runs no more.
pub fn stop() {
    let was = with(|s| {
        let was = s.running;
        if was {
            s.running = false;
            s.generation += 1;
        }
        was
    });
    if !was {
        return;
    }
    backend::stop();
    ON_CHANGE.with(|c| *c.borrow_mut() = None);
    with(|s| {
        s.snap = Snapshot::default();
        s.have = false;
    });
}

pub fn running() -> bool {
    with(|s| s.running)
}

/// The position now, carried on from the reading: -1 when unreported.
pub fn live_position(s: &Snapshot) -> f64 {
    if s.position < 0.0 {
        return -1.0;
    }
    let mut p = s.position;
    if s.advancing {
        p += s.position_at.elapsed().as_secs_f64() * if s.rate > 0.0 { s.rate } else { 1.0 };
    }
    if s.duration >= 0.0 && p > s.duration {
        p = s.duration;
    }
    p
}

/// Asks the current session to do it. False when there is none, or it said no. Waits
/// half a second at most: a player that has not answered by then has the command, and it
/// counts as sent.
pub fn send(c: Command) -> bool {
    backend::send(c)
}

#[cfg(all(test, target_os = "macos"))]
fn backend_read_for_test() -> Snapshot {
    backend::read()
}

/// What the watcher thread waits on: woken by an event, set_options or stop.
mod signal {
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    static STATE: Mutex<(bool, bool)> = Mutex::new((false, false));
    static CV: Condvar = Condvar::new();

    pub fn wake() {
        STATE.lock().unwrap_or_else(|e| e.into_inner()).0 = true;
        CV.notify_all();
    }

    pub fn stop() {
        STATE.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
        CV.notify_all();
    }

    pub fn reset() {
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = (false, false);
    }

    /// Waits `ms` at most; true when told to stop.
    pub fn wait(ms: u32) -> bool {
        let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let (mut g, _) = CV.wait_timeout_while(g, Duration::from_millis(u64::from(ms)), |s| !s.0 && !s.1).unwrap_or_else(|e| e.into_inner());
        g.0 = false;
        g.1
    }

    #[cfg_attr(not(all(target_os = "linux", not(target_os = "android"))), allow(dead_code))]
    pub fn stopping() -> bool {
        STATE.lock().unwrap_or_else(|e| e.into_inner()).1
    }
}

/// A command thread's job queue: `send` waits for the answer a while.
#[allow(dead_code)]
mod jobs {
    use super::Command;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;

    pub enum Job {
        Probe(Sender<bool>),
        Send(Command, Sender<bool>),
    }

    static QUEUE: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();

    /// Submits to the command thread (started on first use, running `serve`).
    pub fn submit(job: impl FnOnce(Sender<bool>) -> Job, wait_ms: u64, serve: fn(Receiver<Job>)) -> Option<bool> {
        let q = QUEUE.get_or_init(|| {
            let (tx, rx) = channel();
            std::thread::Builder::new().name("rdil-nowplaying-commands".into()).spawn(move || serve(rx)).ok();
            Mutex::new(tx)
        });
        let (tx, rx) = channel();
        q.lock().unwrap_or_else(|e| e.into_inner()).send(job(tx)).ok()?;
        rx.recv_timeout(Duration::from_millis(wait_ms)).ok()
    }
}

#[cfg(windows)]
mod backend {
    use super::jobs::{Job, submit};
    use super::{Command, Snapshot, artwork_kept, options, publish, signal};
    use rdil_sys::media_session as ms;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::mpsc::Receiver;
    use std::thread::JoinHandle;
    use std::time::Instant;

    const MANAGER_RETRY_MS: u32 = 10_000;
    static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

    fn status_text(s: i32) -> &'static str {
        match s {
            4 => "playing",
            5 => "paused",
            3 | 1 | 0 => "stopped",
            2 => "changing",
            _ => "",
        }
    }

    fn type_text(t: Option<i32>) -> String {
        match t {
            Some(1) => "music",
            Some(2) => "video",
            Some(3) => "image",
            _ => "",
        }
        .into()
    }

    /// 100 ns ticks as seconds; -1 past a day or below zero.
    fn seconds(t: i64) -> f64 {
        let v = t as f64 / 1e7;
        if !(0.0..=86_400.0).contains(&v) { -1.0 } else { v }
    }

    fn read(m: &ms::Manager, cur: &mut Option<ms::Session>) -> Snapshot {
        let mut s = Snapshot { sessions: m.session_count().unwrap_or(-1), ..Default::default() };
        let now = m.current();
        let same = matches!((&now, &*cur), (Some(a), Some(b)) if a.same(b));
        if !same {
            *cur = now.map(|mut n| {
                n.watch(signal::wake);
                n
            });
        }
        let Some(session) = cur.as_ref() else { return s };
        let r = session.read();
        s.valid = true;
        s.app_id = r.app_id;
        let mut rate = 1.0;
        if let Some(st) = r.status {
            s.status = status_text(st).into();
        }
        s.kind = type_text(r.playback_type);
        s.shuffle = r.shuffle.map_or(-1, i32::from);
        s.repeat = match r.repeat {
            Some(0) => "none",
            Some(1) => "track",
            Some(_) => "list",
            None => "",
        }
        .into();
        if let Some(v) = r.rate {
            s.rate = v;
            rate = v;
        }
        if let Some(c) = r.controls {
            s.controls_known = true;
            s.controls = super::Controls { play: c[0], pause: c[1], play_pause: c[2], stop: c[3], next: c[4], previous: c[5], seek: c[6], shuffle: c[7], repeat: c[8] };
        }
        if let Some((start, end, pos, updated)) = r.timeline {
            let (st, en, p) = (seconds(start), seconds(end), seconds(pos));
            if en > 0.0 && p >= 0.0 {
                let base = st.max(0.0);
                s.duration = en - base;
                s.position = p - base;
                if updated != 0 && s.status == "playing" {
                    let age = (ms::file_time_now() - updated) as f64 / 1e7;
                    if age > 0.0 && age < 3600.0 {
                        s.position += age * rate;
                    }
                }
                s.position = s.position.clamp(0.0, s.duration.max(0.0));
            }
        }
        s.position_at = Instant::now();
        s.advancing = s.status == "playing";
        if let Some(p) = r.props {
            s.title = p.title.clone();
            s.artist = p.artist.clone();
            s.album = p.album.clone();
            s.album_artist = p.album_artist.clone();
            s.subtitle = p.subtitle.clone();
            if p.track_number > 0 {
                s.track_number = p.track_number;
            }
            if p.track_count > 0 {
                s.track_count = p.track_count;
            }
            if s.kind.is_empty() {
                s.kind = type_text(p.playback_type);
            }
            s.genres = p.genres.join(", ");
            if options().artwork
                && let Some((bytes, mime)) = artwork_kept(&s).or_else(|| p.artwork())
            {
                s.artwork = bytes;
                s.artwork_mime = mime;
            }
        }
        s
    }

    fn run() {
        while !signal::stopping() {
            let Some(manager) = ms::Manager::request(Some(signal::wake)) else {
                if signal::wait(MANAGER_RETRY_MS) {
                    break;
                }
                continue;
            };
            let mut cur = None;
            loop {
                publish(read(&manager, &mut cur));
                if signal::wait(options().resync_ms) {
                    break;
                }
            }
            drop(cur);
            break;
        }
    }

    fn serve(rx: Receiver<Job>) {
        let mut own: Option<ms::Manager> = None;
        for job in rx {
            match job {
                Job::Probe(tx) => {
                    let _ = tx.send(ms::class_available());
                }
                Job::Send(c, tx) => {
                    if own.is_none() {
                        own = ms::Manager::request(None);
                    }
                    let cmd = match c {
                        Command::Play => ms::Command::Play,
                        Command::Pause => ms::Command::Pause,
                        Command::PlayPause => ms::Command::PlayPause,
                        Command::Stop => ms::Command::Stop,
                        Command::Next => ms::Command::Next,
                        Command::Previous => ms::Command::Previous,
                    };
                    let ok = own.as_ref().and_then(ms::Manager::current).is_some_and(|s| s.command(cmd));
                    let _ = tx.send(ok);
                }
            }
        }
    }

    pub fn available() -> bool {
        static KNOWN: AtomicI32 = AtomicI32::new(-1);
        let k = KNOWN.load(Ordering::Relaxed);
        if k >= 0 {
            return k == 1;
        }
        // on the command thread (its apartment), a second at most
        match submit(Job::Probe, 1000, serve) {
            Some(v) => {
                KNOWN.store(i32::from(v), Ordering::Relaxed);
                v
            }
            None => false,
        }
    }

    pub fn start() -> bool {
        let mut t = THREAD.lock().unwrap_or_else(|e| e.into_inner());
        if t.is_some() {
            return true;
        }
        signal::reset();
        *t = std::thread::Builder::new().name("rdil-nowplaying".into()).spawn(run).ok();
        t.is_some()
    }

    pub fn stop() {
        signal::stop();
        if let Some(h) = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = h.join();
        }
    }

    pub fn wake() {
        signal::wake();
    }

    pub fn send(c: Command) -> bool {
        submit(|tx| Job::Send(c, tx), 500, serve).unwrap_or(true)
    }
}

#[cfg(all(target_os = "linux", not(target_os = "android")))]
mod backend {
    use super::{Command, Snapshot, artwork_kept, options, publish, signal};
    use rdil_dbus::{Connection, Message, Value};
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::mpsc::{Sender, channel};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    const PREFIX: &str = "org.mpris.MediaPlayer2.";
    const PATH: &str = "/org/mpris/MediaPlayer2";
    const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
    const MAX_ART: usize = 4 * 1024 * 1024;

    static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
    /// send()'s requests, served by the watcher (it knows the current player); None when
    /// the watcher is not running.
    static REQUESTS: Mutex<Option<VecDeque<(Command, Sender<bool>)>>> = Mutex::new(None);

    fn join(v: Option<&Value>) -> String {
        let Some(v) = v else { return String::new() };
        let a = v.unwrap();
        if let Some(s) = a.str() {
            return s.to_string();
        }
        a.items().iter().filter_map(|x| x.unwrap().str()).collect::<Vec<_>>().join(", ")
    }

    /// %XX escapes undone; None at a broken one (DIL review 2026-11-08: checked escapes).
    pub(super) fn percent_decoded(s: &str) -> Option<String> {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' {
                let h = core::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(h, 16).ok()?);
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).ok()
    }

    fn read_art(url: &str) -> Option<(Vec<u8>, String)> {
        let path = percent_decoded(url.strip_prefix("file://")?)?;
        let bytes = std::fs::read(path).ok()?;
        if bytes.is_empty() || bytes.len() > MAX_ART {
            return None;
        }
        let png = bytes.len() > 4 && bytes[0] == 0x89 && bytes[1] == b'P';
        Some((bytes, if png { "image/png" } else { "image/jpeg" }.into()))
    }

    fn players(c: &mut Connection) -> Vec<(String, Value)> {
        let Ok(r) = c.call(Message::call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListNames", Vec::new()), 2000) else { return Vec::new() };
        if r.is_error() || r.body.is_empty() {
            return Vec::new();
        }
        let names: Vec<String> = r.body[0].items().iter().filter_map(|n| n.str()).filter(|n| n.starts_with(PREFIX)).map(str::to_string).collect();
        names
            .into_iter()
            .filter_map(|name| {
                let r = c.call(Message::call(&name, PATH, "org.freedesktop.DBus.Properties", "GetAll", vec![Value::Str(PLAYER.into())]), 2000).ok()?;
                (!r.is_error() && !r.body.is_empty()).then(|| (name, r.body[0].clone()))
            })
            .collect()
    }

    fn read(c: &mut Connection, current: &mut String) -> Snapshot {
        let ps = players(c);
        let mut s = Snapshot { sessions: ps.len() as i32, ..Default::default() };
        let cur = ps
            .iter()
            .find(|(_, p)| p.get("PlaybackStatus").and_then(|v| v.unwrap().str()) == Some("Playing"))
            .or_else(|| ps.iter().find(|(_, p)| p.get("Metadata").is_some_and(|m| m.unwrap().get("xesam:title").is_some())))
            .or(ps.first());
        *current = cur.map(|c| c.0.clone()).unwrap_or_default();
        let Some((name, p)) = cur else { return s };
        let flag = |k: &str| p.get(k).and_then(|v| v.unwrap().bool());
        s.valid = true;
        s.app_id = name[PREFIX.len()..].to_string();
        if let Some(st) = p.get("PlaybackStatus").and_then(|v| v.unwrap().str()) {
            s.status = match st {
                "Playing" => "playing",
                "Paused" => "paused",
                "Stopped" => "stopped",
                _ => "",
            }
            .into();
        }
        if let Some(v) = flag("Shuffle") {
            s.shuffle = i32::from(v);
        }
        if let Some(l) = p.get("LoopStatus").and_then(|v| v.unwrap().str()) {
            s.repeat = match l {
                "None" => "none",
                "Track" => "track",
                "Playlist" => "list",
                _ => "",
            }
            .into();
        }
        if let Some(r) = p.get("Rate").and_then(|v| v.unwrap().real()) {
            s.rate = r;
        }
        s.controls_known = true;
        let control = flag("CanControl").unwrap_or(true);
        let c2 = &mut s.controls;
        c2.play = flag("CanPlay") == Some(true);
        c2.pause = flag("CanPause") == Some(true);
        c2.play_pause = c2.play || c2.pause;
        c2.next = flag("CanGoNext") == Some(true);
        c2.previous = flag("CanGoPrevious") == Some(true);
        c2.seek = flag("CanSeek") == Some(true);
        c2.stop = control;
        c2.shuffle = control && p.get("Shuffle").is_some();
        c2.repeat = control && p.get("LoopStatus").is_some();
        let mut art = String::new();
        if let Some(m) = p.get("Metadata").map(Value::unwrap) {
            s.title = join(m.get("xesam:title"));
            s.artist = join(m.get("xesam:artist"));
            s.album = join(m.get("xesam:album"));
            s.album_artist = join(m.get("xesam:albumArtist"));
            s.genres = join(m.get("xesam:genre"));
            if let Some(t) = m.get("xesam:trackNumber").and_then(|v| v.unwrap().sint())
                && t > 0
            {
                s.track_number = t as i32;
            }
            if let Some(l) = m.get("mpris:length").and_then(|v| v.unwrap().sint())
                && l > 0
            {
                s.duration = l as f64 / 1e6;
            }
            art = join(m.get("mpris:artUrl"));
        }
        let name = name.clone();
        if let Ok(r) = c.call(Message::call(&name, PATH, "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(PLAYER.into()), Value::Str("Position".into())]), 1000)
            && !r.is_error()
            && let Some(us) = r.body.first().and_then(|v| v.unwrap().sint())
        {
            let pos = us as f64 / 1e6;
            if pos >= 0.0 {
                s.position = if s.duration > 0.0 && pos > s.duration { s.duration } else { pos };
            }
        }
        s.position_at = Instant::now();
        s.advancing = s.status == "playing";
        if options().artwork
            && let Some((b, m)) = artwork_kept(&s).or_else(|| if art.is_empty() { None } else { read_art(&art) })
        {
            s.artwork = b;
            s.artwork_mime = m;
        }
        s
    }

    fn member(c: Command) -> &'static str {
        match c {
            Command::Play => "Play",
            Command::Pause => "Pause",
            Command::PlayPause => "PlayPause",
            Command::Stop => "Stop",
            Command::Next => "Next",
            Command::Previous => "Previous",
        }
    }

    fn serve_requests(c: &mut Connection, current: &str) {
        loop {
            let Some((cmd, tx)) = REQUESTS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(VecDeque::pop_front) else { return };
            let ok = !current.is_empty() && c.call(Message::call(current, PATH, PLAYER, member(cmd), Vec::new()), 2000).is_ok_and(|r| !r.is_error());
            let _ = tx.send(ok);
        }
    }

    fn run(mut c: Connection) {
        c.add_match(&format!("type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='{PATH}'"));
        c.add_match("type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged'");
        let mut current = String::new();
        let mut dirty = true;
        let mut next = Instant::now();
        while !signal::stopping() {
            serve_requests(&mut c, &current);
            if dirty || Instant::now() >= next {
                publish(read(&mut c, &mut current));
                next = Instant::now() + Duration::from_millis(u64::from(options().resync_ms));
                c.dispatch();
                dirty = false;
            }
            // the bus, or a wake (options, a request), or the re-read's time: whichever first
            let left = next.saturating_duration_since(Instant::now()).as_millis().min(50) as u32;
            if rdil_sys::linux::sys::readable(c.fd(), left) {
                for m in c.dispatch() {
                    let player = m.member == "PropertiesChanged" || m.body.first().and_then(Value::str).is_some_and(|n| n.starts_with(PREFIX));
                    dirty |= player;
                }
            }
            if !c.connected() {
                break;
            }
            if signal::wait(0) {
                break;
            }
        }
        // what is still waiting fails
        if let Some(q) = REQUESTS.lock().unwrap_or_else(|e| e.into_inner()).take() {
            for (_, tx) in q {
                let _ = tx.send(false);
            }
        }
    }

    pub fn available() -> bool {
        Connection::session().is_ok()
    }

    pub fn start() -> bool {
        let mut t = THREAD.lock().unwrap_or_else(|e| e.into_inner());
        if t.as_ref().is_some_and(|h| !h.is_finished()) {
            return true;
        }
        let Ok(c) = Connection::session() else { return false };
        signal::reset();
        *REQUESTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(VecDeque::new());
        *t = std::thread::Builder::new().name("rdil-nowplaying".into()).spawn(move || run(c)).ok();
        t.is_some()
    }

    pub fn stop() {
        signal::stop();
        if let Some(h) = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = h.join();
        }
    }

    pub fn wake() {
        signal::wake();
    }

    pub fn send(c: Command) -> bool {
        let (tx, rx) = channel();
        {
            let mut q = REQUESTS.lock().unwrap_or_else(|e| e.into_inner());
            let Some(q) = q.as_mut() else { return false };
            q.push_back((c, tx));
        }
        signal::wake();
        rx.recv_timeout(Duration::from_millis(500)).unwrap_or(true)
    }
}

#[cfg(target_os = "macos")]
mod backend {
    //! The private MediaRemote framework (DIL's dil_nowplaying_macos.mm, rdil-sys
    //! macos/mediaremote.rs), polled on a thread of this module's own every resync_ms: the
    //! change notifications are one more private name to depend on, and the query is local
    //! and cheap. macOS 15.4 and later answer only programs Apple has entitled: there the
    //! reading stays not valid. No capability set (controls_known stays false) and one
    //! aggregated session. Shuffle and repeat follow the numbering observed in practice (1
    //! off; repeat 2 track, 3 list); anything else is reported unknown rather than guessed.

    use super::{Command, Snapshot, artwork_kept, options, publish, signal};
    use rdil_sys::macos::mediaremote as mr;
    use std::sync::Mutex;
    use std::time::Instant;

    static THREAD: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);

    fn kind_of(raw: &str) -> String {
        if raw.contains("Music") {
            "music"
        } else if raw.contains("Video") {
            "video"
        } else if raw.contains("Image") || raw.contains("Photo") {
            "image"
        } else {
            ""
        }
        .into()
    }

    pub(super) fn read() -> Snapshot {
        let mut x = Snapshot::default();
        let Some(i) = mr::read(options().artwork) else { return x };
        x.valid = true;
        x.title = i.title;
        x.artist = i.artist;
        x.album = i.album;
        x.album_artist = i.album_artist;
        x.subtitle = i.subtitle;
        x.genres = i.genre;
        x.kind = kind_of(&i.media_type);
        if i.track_number > 0.0 {
            x.track_number = i.track_number as i32;
        }
        if i.track_count > 0.0 {
            x.track_count = i.track_count as i32;
        }
        x.shuffle = match i.shuffle as i32 {
            1 => 0,
            2 | 3 => 1,
            _ => -1,
        };
        x.repeat = match i.repeat as i32 {
            1 => "none",
            2 => "track",
            3 => "list",
            _ => "",
        }
        .into();
        // the rate is the reliable part: 0 paused, anything else playing; no rate at all is
        // something loaded but not started
        if i.rate >= 0.0 {
            x.status = if i.rate != 0.0 { "playing" } else { "paused" }.into();
            x.rate = i.rate;
        } else {
            x.status = "stopped".into();
        }
        x.duration = i.duration;
        if i.elapsed >= 0.0 {
            // a reading at Timestamp, refreshed every few seconds: carried on to now
            x.position = i.elapsed;
            if let Some(age) = i.stamp_age
                && x.status == "playing"
                && age > 0.0
                && age < 3600.0
            {
                x.position += age * if i.rate > 0.0 { i.rate } else { 1.0 };
            }
            if x.duration >= 0.0 && x.position > x.duration {
                x.position = x.duration;
            }
        }
        x.app_id = mr::app_id();
        if let Some((a, m)) = i.artwork {
            x.artwork = a;
            x.artwork_mime = m;
        }
        // the dictionary can lag a poll behind a track that ended: a "playing" over
        // silence is the one wrong answer worth a second query
        if x.status == "playing" && mr::is_playing() == Some(false) {
            x.status = "paused".into();
        }
        x.sessions = 1;
        if options().artwork
            && x.artwork.is_empty()
            && let Some((a, m)) = artwork_kept(&x)
        {
            x.artwork = a;
            x.artwork_mime = m;
        }
        x.position_at = Instant::now();
        x.advancing = x.status == "playing";
        x
    }

    fn run() {
        loop {
            publish(read());
            if signal::wait(options().resync_ms) {
                return;
            }
        }
    }

    pub fn available() -> bool {
        mr::available()
    }

    pub fn start() -> bool {
        if !available() {
            return false;
        }
        let mut t = THREAD.lock().unwrap_or_else(|e| e.into_inner());
        if t.as_ref().is_some_and(|h| !h.is_finished()) {
            return true;
        }
        signal::reset();
        *t = std::thread::Builder::new().name("rdil-nowplaying".into()).spawn(run).ok();
        t.is_some()
    }

    pub fn stop() {
        signal::stop();
        if let Some(h) = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = h.join();
        }
    }

    pub fn wake() {
        signal::wake();
    }

    pub fn send(c: Command) -> bool {
        let cmd = match c {
            Command::Play => 0,
            Command::Pause => 1,
            Command::PlayPause => 2,
            Command::Stop => 3,
            Command::Next => 4,
            Command::Previous => 5,
        };
        let ok = mr::send(cmd);
        signal::wake();
        ok
    }
}

#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", not(target_os = "android")))))]
mod backend {
    use super::Command;
    pub fn available() -> bool {
        false
    }
    pub fn start() -> bool {
        false
    }
    pub fn stop() {}
    pub fn wake() {}
    pub fn send(_c: Command) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_not_the_position_going_on() {
        let t0 = Instant::now();
        let a = Snapshot { valid: true, title: "x".into(), advancing: true, position: 10.0, position_at: t0, rate: 1.0, duration: 100.0, ..Default::default() };
        let b = Snapshot { position: 12.0, position_at: t0 + std::time::Duration::from_secs(2), ..a.clone() };
        assert!(!changed(&a, &b), "on by itself");
        let c = Snapshot { position: 40.0, ..b.clone() };
        assert!(changed(&a, &c), "a seek");
        let d = Snapshot { title: "y".into(), ..b.clone() };
        assert!(changed(&a, &d), "a new track");
        let e = Snapshot { advancing: false, position: 12.0, ..b };
        assert!(changed(&a, &e), "paused");
    }

    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    #[test]
    fn art_paths_decode_checked() {
        assert_eq!(backend::percent_decoded("/a%20b.png").as_deref(), Some("/a b.png"));
        assert_eq!(backend::percent_decoded("/a%2"), None);
    }

    #[test]
    fn live_position_moves_while_playing() {
        let s = Snapshot { position: 5.0, advancing: true, rate: 2.0, duration: 6.0, position_at: Instant::now() - std::time::Duration::from_secs(1), ..Default::default() };
        assert_eq!(live_position(&s), 6.0, "held to the duration");
        assert_eq!(live_position(&Snapshot::default()), -1.0);
    }

    /// DIL's desktop-system nowplaying case: available() is remembered, a reading comes.
    /// MediaRemote is there; a query answers (or is refused, from macOS 15.4 on, to a
    /// program Apple has not entitled) within its wait, and a refusal is not valid.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_mac_answers_or_refuses_in_time() {
        assert!(super::available());
        let t = std::time::Instant::now();
        let s = super::backend_read_for_test();
        eprintln!("valid {} status {:?} app {:?} in {:?}", s.valid, s.status, s.app_id, t.elapsed());
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
        if !s.valid {
            assert_eq!(s.sessions, -1);
        }
    }

    #[cfg(windows)]
    #[test]
    fn reads_this_machine() {
        let a = available();
        let t = Instant::now();
        for _ in 0..100 {
            assert_eq!(available(), a);
        }
        assert!(t.elapsed().as_millis() < 50, "available() is remembered");
        if !a {
            return;
        }
        // the backend's reading, without a frame thread: start the thread and look
        with(|s| {
            s.running = true;
            s.generation += 1;
            s.opts.artwork = true;
        });
        assert!(backend::start());
        let until = Instant::now() + std::time::Duration::from_secs(10);
        while Instant::now() < until && !with(|s| s.have) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let s = current();
        backend::stop();
        with(|s| s.running = false);
        assert!(with(|s| s.have), "a reading came");
        assert!(s.sessions >= 0, "sessions counted ({})", s.sessions);
        // what is playing is the user's: said by size only
        eprintln!("now playing: valid {}, title {} chars, {} ({}), {} sessions, cover {} bytes {}", s.valid, s.title.chars().count(), s.status, s.kind, s.sessions, s.artwork.len(), s.artwork_mime);
        if !s.artwork.is_empty() {
            assert!(s.artwork_mime.starts_with("image/"));
        }
        // nothing playing: a command reaches no one and says so quickly
        if !s.valid {
            assert!(!send(Command::Pause));
        }
    }
}
