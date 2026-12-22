//! The private MediaRemote framework, opened at run time (DIL's dil_nowplaying_macos.mm, the
//! part that speaks to the system; rdil-nowplaying turns the answers into a Snapshot).
//!
//! Opened rather than linked, so a system without it, or one that refuses it (macOS 15.4
//! and later answer only programs Apple has entitled), is a normal condition: the
//! dictionary comes back empty and [`read`] says None. Each query answers on a queue of
//! ours and is waited for.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::dl::Library;
use super::oneshot::{Descriptor, Literal, Waiter, block_for, take_waiter};
use super::objc::{self, Id, msg, ns_string, string_of};
use core::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

type GetInfo = unsafe extern "C" fn(*mut c_void, Id);
type GetBool = unsafe extern "C" fn(*mut c_void, Id);
type GetPid = unsafe extern "C" fn(*mut c_void, Id);
type SendCommand = unsafe extern "C" fn(i32, *const c_void) -> u8;

struct Remote {
    _lib: Library,
    get_info: GetInfo,
    is_playing: Option<GetBool>,
    get_pid: Option<GetPid>,
    send: Option<SendCommand>,
    queue: usize,
}

// SAFETY: function pointers and a dispatch queue, both usable from any thread.
unsafe impl Send for Remote {}
// SAFETY: as above.
unsafe impl Sync for Remote {}

#[link(name = "System")]
unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attr: *mut c_void) -> *mut c_void;
}

fn remote() -> Option<&'static Remote> {
    static R: OnceLock<Option<Remote>> = OnceLock::new();
    R.get_or_init(|| {
        let lib = Library::open(&[c"/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote"])?;
        let f = |n: &core::ffi::CStr| lib.symbol(n);
        let get_info = f(c"MRMediaRemoteGetNowPlayingInfo")?;
        let is_playing = f(c"MRMediaRemoteGetNowPlayingApplicationIsPlaying");
        let get_pid = f(c"MRMediaRemoteGetNowPlayingApplicationPID");
        let send = f(c"MRMediaRemoteSendCommand");
        unsafe {
            Some(Remote {
                get_info: core::mem::transmute::<*mut c_void, GetInfo>(get_info),
                is_playing: is_playing.map(|p| core::mem::transmute::<*mut c_void, GetBool>(p)),
                get_pid: get_pid.map(|p| core::mem::transmute::<*mut c_void, GetPid>(p)),
                send: send.map(|p| core::mem::transmute::<*mut c_void, SendCommand>(p)),
                queue: dispatch_queue_create(c"rdil.nowplaying".as_ptr(), core::ptr::null_mut()) as usize,
                _lib: lib,
            })
        }
    })
    .as_ref()
}

/// Whether the framework and its query are there (not whether it answers).
pub fn available() -> bool {
    remote().is_some()
}

/// What the dictionary said; numbers are -1 where it said nothing.
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub subtitle: String,
    pub genre: String,
    pub media_type: String,
    pub track_number: f64,
    pub track_count: f64,
    pub shuffle: f64,
    pub repeat: f64,
    pub rate: f64,
    pub duration: f64,
    pub elapsed: f64,
    /// seconds since the elapsed time was true, when it says
    pub stamp_age: Option<f64>,
    /// the cover's bytes and MIME type, when asked for and not over 4 MB
    pub artwork: Option<(Vec<u8>, String)>,
}

const KEY: &str = "kMRMediaRemoteNowPlayingInfo";
const MAX_ARTWORK: usize = 4 * 1024 * 1024;

fn value(d: Id, k: &str) -> Id {
    msg!(Id; d, "objectForKey:", ns_string(&format!("{KEY}{k}")) => Id)
}

fn text(d: Id, k: &str) -> String {
    let v = value(d, k);
    if !v.is_null() && objc::is_kind(v, c"NSString") { string_of(v) } else { String::new() }
}

fn num(d: Id, k: &str) -> f64 {
    let v = value(d, k);
    if !v.is_null() && objc::is_kind(v, c"NSNumber") { msg!(f64; v, "doubleValue") } else { -1.0 }
}

/// Whether the query out asks for the cover (one at a time: the watcher thread's).
static WANT_ARTWORK: AtomicBool = AtomicBool::new(false);

extern "C" fn on_info(block: *const Literal, dict: Id) {
    let w = unsafe { take_waiter::<Option<Info>>(block) };
    let _pool = objc::Pool::new();
    let artwork = WANT_ARTWORK.load(Ordering::Relaxed);
    let count: usize = if dict.is_null() { 0 } else { msg!(usize; dict, "count") };
    let info = (count > 0).then(|| {
        let mut x = Info {
            title: text(dict, "Title"),
            artist: text(dict, "Artist"),
            album: text(dict, "Album"),
            album_artist: text(dict, "AlbumArtist"),
            subtitle: text(dict, "Subtitle"),
            genre: text(dict, "Genre"),
            media_type: text(dict, "MediaType"),
            track_number: num(dict, "TrackNumber"),
            track_count: num(dict, "TotalTrackCount"),
            shuffle: num(dict, "ShuffleMode"),
            repeat: num(dict, "RepeatMode"),
            rate: num(dict, "PlaybackRate"),
            duration: num(dict, "Duration"),
            elapsed: num(dict, "ElapsedTime"),
            stamp_age: None,
            artwork: None,
        };
        let stamp = value(dict, "Timestamp");
        if !stamp.is_null() && objc::is_kind(stamp, c"NSDate") {
            x.stamp_age = Some(-msg!(f64; stamp, "timeIntervalSinceNow"));
        }
        if artwork {
            let a = value(dict, "ArtworkData");
            if !a.is_null() && objc::is_kind(a, c"NSData") {
                let n: usize = msg!(usize; a, "length");
                let p: *const u8 = msg!(*const u8; a, "bytes");
                if n > 0 && n <= MAX_ARTWORK && !p.is_null() {
                    let bytes = unsafe { core::slice::from_raw_parts(p, n) }.to_vec();
                    let mime = text(dict, "ArtworkMIMEType");
                    x.artwork = Some((bytes, if mime.starts_with("image/") { mime } else { "image/jpeg".into() }));
                }
            }
        }
        x
    });
    w.set(info);
}

extern "C" fn on_bool(block: *const Literal, v: objc::Bool) {
    let w = unsafe { take_waiter::<bool>(block) };
    w.set(objc::is(v));
}

extern "C" fn on_pid(block: *const Literal, pid: i32) {
    let w = unsafe { take_waiter::<i32>(block) };
    w.set(pid);
}

static INFO_DESC: Descriptor = Descriptor::new(c"v@?@");
static BOOL_DESC: Descriptor = Descriptor::new(c"v@?B");
static PID_DESC: Descriptor = Descriptor::new(c"v@?i");

/// The now-playing dictionary (two seconds at most); None when nothing plays, or the
/// system will not say.
pub fn read(artwork: bool) -> Option<Info> {
    let r = remote()?;
    WANT_ARTWORK.store(artwork, Ordering::Relaxed);
    let w: Arc<Waiter<Option<Info>>> = Arc::default();
    let block = block_for(on_info as *const c_void, &INFO_DESC, &w);
    unsafe { (r.get_info)(r.queue as *mut c_void, (&block as *const Literal) as Id) };
    w.wait(Some(Duration::from_secs(2))).flatten()
}

/// Whether the player says it is playing (a second at most); None when it does not answer.
pub fn is_playing() -> Option<bool> {
    let r = remote()?;
    let f = r.is_playing?;
    let w: Arc<Waiter<bool>> = Arc::default();
    let block = block_for(on_bool as *const c_void, &BOOL_DESC, &w);
    unsafe { f(r.queue as *mut c_void, (&block as *const Literal) as Id) };
    w.wait(Some(Duration::from_secs(1)))
}

/// The playing program's bundle id (or name); "" when unknown.
pub fn app_id() -> String {
    let Some(r) = remote() else { return String::new() };
    let Some(f) = r.get_pid else { return String::new() };
    let w: Arc<Waiter<i32>> = Arc::default();
    let block = block_for(on_pid as *const c_void, &PID_DESC, &w);
    unsafe { f(r.queue as *mut c_void, (&block as *const Literal) as Id) };
    let Some(pid) = w.wait(Some(Duration::from_secs(1))).filter(|&p| p > 0) else { return String::new() };
    let _pool = objc::Pool::new();
    let a: Id = msg!(Id; objc::class(c"NSRunningApplication"), "runningApplicationWithProcessIdentifier:", pid => i32);
    if a.is_null() {
        return String::new();
    }
    let id: Id = msg!(Id; a, "bundleIdentifier");
    let n = if id.is_null() { msg!(Id; a, "localizedName") } else { id };
    string_of(n)
}

/// MRMediaRemoteCommand: play 0, pause 1, toggle 2, stop 3, next 4, previous 5.
pub fn send(command: i32) -> bool {
    remote().and_then(|r| r.send).is_some_and(|f| unsafe { f(command, core::ptr::null()) } != 0)
}
