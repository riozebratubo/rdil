//! rdil-video: video files played through FFmpeg (DIL's dil/video; the app's VIDEO, the
//! facade's `video` feature, with AUDIO for the sound).
//!
//! FFmpeg's shared libraries sit beside the program (or in the DIL install this crate was
//! built against) and are loaded the first time something here needs them; preload() does
//! that on a thread of its own. A build or a machine without them answers available()
//! with why and plays nothing.
//!
//! The `Video` element ([`VideoItem`]) is what plays one on screen. What is here beside it
//! is for the app's Rust: a first frame to show as a poster, and which videos to keep
//! ready for the moment they are browsed to. Everything that plays starts muted.
//!
//! The GPU decodes where it can: D3D11VA under the Direct3D 11 renderer, VA-API under the
//! OpenGL one on Linux (gpu_*.rs). No picture passes through the CPU then, and any step
//! that fails falls back to it: FFmpeg's own decoders and converters. DIL_VIDEO_CPU=1 keeps
//! everything there.

pub mod convert;
pub mod element;
pub mod ff;
#[cfg_attr(all(rdil_ffmpeg, windows), path = "gpu_d3d11.rs")]
#[cfg_attr(all(rdil_ffmpeg, target_os = "linux", not(target_os = "android")), path = "gpu_vaapi.rs")]
#[cfg_attr(all(rdil_ffmpeg, target_os = "android"), path = "gpu_mediacodec.rs")]
#[cfg_attr(all(rdil_ffmpeg, target_os = "macos"), path = "gpu_videotoolbox.rs")]
#[cfg_attr(not(all(rdil_ffmpeg, any(windows, target_os = "linux", target_os = "macos", target_os = "android"))), path = "gpu_none.rs")]
mod gpu;
pub mod player;

pub use element::{Presenter, VideoItem};
pub use player::{Frame, Player};

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static LOADED: OnceLock<Result<(), String>> = OnceLock::new();
static PRELOAD_STARTED: AtomicBool = AtomicBool::new(false);

/// Whether FFmpeg could be loaded, and why not. May block while it loads (tens of
/// milliseconds): any thread, but not the frame thread on a cold start.
pub fn available() -> Result<(), String> {
    LOADED.get_or_init(ff::load).clone()
}

/// Starts loading FFmpeg on a thread of its own, if it has not been.
pub fn preload() {
    if PRELOAD_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new().name("rdil-video-load".into()).spawn(|| {
        let _ = available();
    });
}

/// Whether FFmpeg has finished loading; starts it if not. Never blocks.
pub fn loaded_now() -> bool {
    if LOADED.get().is_some() {
        return true;
    }
    preload();
    false
}

/// The video's first frame as straight RGBA, top row first, upright by the file's
/// rotation, no larger than box_w x box_h (never enlarged). Decoded on the CPU, on the
/// calling thread: meant for worker threads.
pub fn first_frame(path: &str, box_w: i32, box_h: i32) -> Result<(Vec<u8>, i32, i32), String> {
    available()?;
    player::first_frame(path, box_w, box_h)
}

pub(crate) type Shared = Rc<RefCell<Player>>;

/// The registry the element and set_warm() share (DIL's g_wanted, g_pool, g_active).
#[derive(Default)]
struct Registry {
    wanted: Vec<String>,
    pool: Vec<Shared>,
    active: Option<Shared>,
}

thread_local! {
    static REG: RefCell<Registry> = RefCell::new(Registry::default());
}

/// A player for `path`: the warm one if there is one, else a new one.
pub(crate) fn acquire(path: &str) -> Shared {
    REG.with(|r| {
        let mut r = r.borrow_mut();
        if let Some(i) = r.pool.iter().position(|p| p.borrow().path() == path) {
            return r.pool.remove(i);
        }
        Rc::new(RefCell::new(Player::new(path)))
    })
}

/// A player the element lets go of: kept warm, rewound, if its path is wanted; else
/// torn down (on a thread of its own, by Player's Drop).
pub(crate) fn give_back(p: Shared) {
    REG.with(|r| {
        let mut r = r.borrow_mut();
        if r.active.as_ref().is_some_and(|a| Rc::ptr_eq(a, &p)) {
            r.active = None;
        }
        let path = p.borrow().path().to_string();
        if r.wanted.contains(&path) && !r.pool.iter().any(|q| q.borrow().path() == path) {
            p.borrow_mut().rewind_to_warm();
            r.pool.push(p);
        }
    });
}

pub(crate) fn set_active(p: &Shared) {
    REG.with(|r| r.borrow_mut().active = Some(p.clone()));
}

/// The videos to keep opened with their first frames decoded (the next and the
/// previous, say), so that playing one starts at once. Replaces the list. A video about
/// to be shown belongs on it too: the element takes its player from here. Frame thread.
pub fn set_warm(paths: &[String]) {
    REG.with(|r| {
        let mut r = r.borrow_mut();
        r.wanted = paths.to_vec();
        if !loaded_now() || rdil_render::gpu::device_pending() {
            return;
        }
        r.pool.retain(|p| paths.iter().any(|q| q == p.borrow().path()));
        for path in paths {
            // on screen: it comes back here when it leaves
            if r.active.as_ref().is_some_and(|a| a.borrow().path() == path) {
                continue;
            }
            if !r.pool.iter().any(|q| q.borrow().path() == path) {
                r.pool.push(Rc::new(RefCell::new(Player::new(path))));
            }
        }
    });
}

fn with_active<R>(f: impl FnOnce(&Player) -> R) -> Option<R> {
    REG.with(|r| r.borrow().active.as_ref().and_then(|p| p.try_borrow().ok().map(|p| f(&p))))
}

/// The Video element on screen, if any (the most recent to show a frame).
pub fn active() -> bool {
    REG.with(|r| r.borrow().active.is_some())
}

/// Seconds.
pub fn active_position() -> f64 {
    with_active(Player::position).unwrap_or(0.0)
}

pub fn active_duration() -> f64 {
    with_active(Player::duration).unwrap_or(0.0)
}

pub fn active_has_audio() -> bool {
    with_active(Player::has_audio).unwrap_or(false)
}

/// Why the video on screen cannot play, once it cannot.
pub fn active_failed() -> Option<String> {
    with_active(Player::failed).flatten()
}

pub fn active_seek(seconds: f64) {
    REG.with(|r| {
        if let Some(p) = r.borrow().active.as_ref() {
            p.borrow_mut().seek(seconds);
        }
    });
}

/// How many players are kept warm (tests).
pub fn warm_count() -> usize {
    REG.with(|r| r.borrow().pool.len())
}
