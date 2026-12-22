//! The Global System Media Transport Controls (DIL's dil_nowplaying_win32.cpp's WinRT
//! calls): the media session the taskbar's flyout shows, read through the raw ABI (slots
//! and IIDs from the SDK's windows.media.control.h and windows.storage.streams.h; the
//! parameterized interfaces' IIDs are the header's `__declspec(uuid)` specializations).
//! rdil-nowplaying runs the watcher thread and the commands over these.

use crate::com::{Com, Guid, Hresult, Obj, SLOT_QUERY, slot};
use crate::winrt::{Hstring, factory, g, get_obj, init_apartment, query, take_string};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};

const CLASS_MANAGER: &str = "Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager";
const IID_MANAGER_STATICS: Guid = g(0x2050c4ee, 0x11a0, 0x57de, [0xae, 0xd7, 0xc9, 0x7c, 0x70, 0x33, 0x82, 0x45]);
const IID_ASYNC_INFO: Guid = g(0x00000036, 0x0000, 0x0000, [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
const IID_RANDOM_ACCESS_STREAM: Guid = g(0x905a0fe1, 0xbc53, 0x11df, [0x8c, 0x49, 0x00, 0x1e, 0x4f, 0xc6, 0x86, 0xda]);
const IID_CONTENT_TYPE: Guid = g(0x97d098a5, 0x3b99, 0x4de9, [0x88, 0xa5, 0xe1, 0x1d, 0x2f, 0x50, 0xc7, 0x95]);
const IID_ISTREAM: Guid = g(0x0000000c, 0x0000, 0x0000, [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
const IID_IUNKNOWN: Guid = g(0x00000000, 0x0000, 0x0000, [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
const IID_AGILE: Guid = g(0x94ea2b94, 0xe9cc, 0x49e0, [0xc0, 0xff, 0xee, 0x64, 0xca, 0x8f, 0x5b, 0x90]);
// ITypedEventHandler<Manager, CurrentSessionChangedEventArgs>, <Manager, SessionsChanged...>,
// <Session, TimelinePropertiesChanged...>, <Session, PlaybackInfoChanged...>,
// <Session, MediaPropertiesChanged...>
const IID_ON_CURRENT: Guid = g(0x228bd0ed, 0x1fa2, 0x5e9b, [0xa6, 0xec, 0x42, 0x56, 0x61, 0x73, 0x10, 0x3b]);
const IID_ON_SESSIONS: Guid = g(0x2e2a8630, 0xdc8c, 0x530a, [0x97, 0x46, 0xbc, 0x98, 0x4d, 0x4b, 0x02, 0x9e]);
const IID_ON_TIMELINE: Guid = g(0xe8bf62af, 0xfac1, 0x5fff, [0x90, 0x53, 0x0b, 0xf1, 0x91, 0xae, 0x77, 0x7e]);
const IID_ON_PLAYBACK: Guid = g(0x2bdf1426, 0xd41f, 0x5896, [0x89, 0x7f, 0xef, 0xc0, 0xb0, 0xfa, 0x73, 0x92]);
const IID_ON_PROPERTIES: Guid = g(0x0f2ce2b7, 0xafa7, 0x5ed0, [0x8c, 0xb6, 0x8c, 0x40, 0xcf, 0x9b, 0x3a, 0x5f]);

const MAX_ARTWORK: u64 = 4 * 1024 * 1024;

#[link(name = "shcore")]
unsafe extern "system" {
    fn CreateStreamOverRandomAccessStream(ras: Obj, iid: *const Guid, out: *mut Obj) -> Hresult;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTimePreciseAsFileTime(ft: *mut u64);
    fn Sleep(ms: u32);
}

/// Waits for an IAsyncOperation<T> (5 s at most, as DIL's await) and calls GetResults
/// (slot 8) into `out`.
fn wait_async<T>(op: &Com, out: *mut T) -> bool {
    let Some(info) = query(op, &IID_ASYNC_INFO) else { return false };
    for _ in 0..1000 {
        let mut st = 0i32;
        // SAFETY: IAsyncInfo::get_Status (slot 7).
        if unsafe { slot::<unsafe extern "system" fn(Obj, *mut i32) -> Hresult>(info.0, 7)(info.0, &mut st) } < 0 {
            return false;
        }
        match st {
            // Completed
            1 => {
                // SAFETY: IAsyncOperation<T>::GetResults (slot 8) writes one T.
                return unsafe { slot::<unsafe extern "system" fn(Obj, *mut T) -> Hresult>(op.0, 8)(op.0, out) } >= 0;
            }
            // Started
            0 => {}
            _ => return false,
        }
        // SAFETY: a plain call.
        unsafe { Sleep(5) };
    }
    // SAFETY: IAsyncInfo::Cancel (slot 9).
    unsafe { slot::<unsafe extern "system" fn(Obj) -> Hresult>(info.0, 9)(info.0) };
    false
}

fn wait_obj(op: Option<Com>) -> Option<Com> {
    let op = op?;
    let mut out: Obj = null_mut();
    if !wait_async(&op, &mut out) {
        return None;
    }
    Com::made(0, out).ok()
}

fn get_string(c: &Com, i: usize) -> String {
    let mut h: Hstring = null_mut();
    // SAFETY: the caller names a slot writing one HSTRING.
    if unsafe { slot::<unsafe extern "system" fn(Obj, *mut Hstring) -> Hresult>(c.0, i)(c.0, &mut h) } < 0 {
        return String::new();
    }
    take_string(h)
}

fn get_value<T: Default>(c: &Com, i: usize) -> Option<T> {
    let mut v = T::default();
    // SAFETY: the caller names a slot writing one T.
    (unsafe { slot::<unsafe extern "system" fn(Obj, *mut T) -> Hresult>(c.0, i)(c.0, &mut v) } >= 0).then_some(v)
}

/// IReference<T>'s value (get_Value, slot 6) behind the getter in slot `i`.
fn get_ref<T: Default>(c: &Com, i: usize) -> Option<T> {
    get_value::<T>(&get_obj(c, i)?, 6)
}

// ---- events ----

/// A WinRT delegate made here: whatever handler interface it is asked as, its Invoke
/// (slot 3) calls `wake`. Agile, as DIL's handlers are.
#[repr(C)]
struct Delegate {
    vtbl: *const DelegateVtbl,
    refs: AtomicU32,
    iid: Guid,
    wake: fn(),
}

#[repr(C)]
struct DelegateVtbl {
    query: unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult,
    add_ref: unsafe extern "system" fn(Obj) -> u32,
    release: unsafe extern "system" fn(Obj) -> u32,
    invoke: unsafe extern "system" fn(Obj, Obj, Obj) -> Hresult,
}

static DELEGATE_VTBL: DelegateVtbl = DelegateVtbl { query: d_query, add_ref: d_add_ref, release: d_release, invoke: d_invoke };

unsafe extern "system" fn d_query(this: Obj, iid: *const Guid, out: *mut Obj) -> Hresult {
    // SAFETY: `this` is a Delegate; `iid` and `out` the caller's.
    unsafe {
        if out.is_null() {
            return 0x8000_4003_u32 as i32;
        }
        let d = &*(this as *const Delegate);
        let want = *iid;
        if want == IID_IUNKNOWN || want == d.iid || want == IID_AGILE {
            d.refs.fetch_add(1, Ordering::Relaxed);
            *out = this;
            return 0;
        }
        *out = null_mut();
        0x8000_4002_u32 as i32
    }
}

unsafe extern "system" fn d_add_ref(this: Obj) -> u32 {
    // SAFETY: a live Delegate.
    unsafe { (*(this as *const Delegate)).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn d_release(this: Obj) -> u32 {
    // SAFETY: a live Delegate, made by Box::into_raw; freed at the last count.
    unsafe {
        let left = (*(this as *const Delegate)).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this as *mut Delegate));
        }
        left
    }
}

unsafe extern "system" fn d_invoke(this: Obj, _sender: Obj, _args: Obj) -> Hresult {
    // SAFETY: a live Delegate.
    unsafe { ((*(this as *const Delegate)).wake)() };
    0
}

/// A new delegate of handler interface `iid`, one count held by the Com.
fn delegate(iid: Guid, wake: fn()) -> Com {
    let d = Box::new(Delegate { vtbl: &DELEGATE_VTBL, refs: AtomicU32::new(1), iid, wake });
    Com(Box::into_raw(d) as Obj)
}

/// add_X (slot `add`) with a new delegate: the registration token, or None.
fn subscribe(c: &Com, add: usize, iid: Guid, wake: fn()) -> Option<i64> {
    let d = delegate(iid, wake);
    let mut token = 0i64;
    // SAFETY: an add_ method: (handler, *token); the source keeps its own count.
    (unsafe { slot::<unsafe extern "system" fn(Obj, Obj, *mut i64) -> Hresult>(c.0, add)(c.0, d.0, &mut token) } >= 0).then_some(token)
}

fn unsubscribe(c: &Com, remove: usize, token: Option<i64>) {
    if let Some(t) = token {
        // SAFETY: a remove_ method taking the token.
        unsafe { slot::<unsafe extern "system" fn(Obj, i64) -> Hresult>(c.0, remove)(c.0, t) };
    }
}

// ---- the manager ----

/// Whether the class is there (Windows 10 1809 and later): the factory only, at once.
pub fn class_available() -> bool {
    factory(CLASS_MANAGER, &IID_MANAGER_STATICS).is_some()
}

/// The session manager, with its change events registered while it lives.
pub struct Manager {
    m: Com,
    tokens: [Option<i64>; 2],
}

// SAFETY: the manager is agile (a free-threaded WinRT object); one thread uses it at a time.
unsafe impl Send for Manager {}

impl Manager {
    /// RequestAsync, waited for; `wake` runs (on a system thread) when the current
    /// session or the list of sessions changes.
    pub fn request(wake: Option<fn()>) -> Option<Manager> {
        init_apartment();
        let st = factory(CLASS_MANAGER, &IID_MANAGER_STATICS)?;
        let m = wait_obj(get_obj(&st, 6))?;
        let tokens = match wake {
            Some(w) => [subscribe(&m, 8, IID_ON_CURRENT, w), subscribe(&m, 10, IID_ON_SESSIONS, w)],
            None => [None, None],
        };
        Some(Manager { m, tokens })
    }

    pub fn current(&self) -> Option<Session> {
        get_obj(&self.m, 6).map(|s| Session { s, tokens: [None; 3] })
    }

    /// Sessions held at all; None when it cannot count.
    pub fn session_count(&self) -> Option<i32> {
        let v = get_obj(&self.m, 7)?;
        // IVectorView::get_Size is slot 7
        get_value::<u32>(&v, 7).map(|n| n as i32)
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        unsubscribe(&self.m, 9, self.tokens[0]);
        unsubscribe(&self.m, 11, self.tokens[1]);
    }
}

/// The current session; its change events registered by watch(), removed when it goes.
pub struct Session {
    s: Com,
    tokens: [Option<i64>; 3],
}

// SAFETY: as Manager.
unsafe impl Send for Session {}

/// One reading of a session, as the system reports it.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub app_id: String,
    /// 0 closed, 1 opened, 2 changing, 3 stopped, 4 playing, 5 paused
    pub status: Option<i32>,
    /// 0 unknown, 1 music, 2 video, 3 image
    pub playback_type: Option<i32>,
    pub shuffle: Option<bool>,
    /// 0 none, 1 track, 2 list
    pub repeat: Option<i32>,
    pub rate: Option<f64>,
    /// play, pause, play_pause, stop, next, previous, seek, shuffle, repeat
    pub controls: Option<[bool; 9]>,
    /// start, end, position (100 ns ticks), last updated (FILETIME); None without one
    pub timeline: Option<(i64, i64, i64, i64)>,
    /// the media properties, None when they could not be read
    pub props: Option<Properties>,
}

#[derive(Clone, Debug, Default)]
pub struct Properties {
    pub title: String,
    pub subtitle: String,
    pub album_artist: String,
    pub artist: String,
    pub album: String,
    pub track_number: i32,
    pub track_count: i32,
    pub genres: Vec<String>,
    pub playback_type: Option<i32>,
    thumbnail: Option<Thumb>,
}

#[derive(Clone)]
struct Thumb(Com);

// SAFETY: as Manager.
unsafe impl Send for Thumb {}

impl core::fmt::Debug for Thumb {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Thumb")
    }
}

impl Properties {
    /// The cover's bytes and content type ("image/jpeg" when it says no image type).
    pub fn artwork(&self) -> Option<(Vec<u8>, String)> {
        let r = &self.thumbnail.as_ref()?.0;
        let stream = wait_obj(get_obj(r, 6))?;
        let ras = query(&stream, &IID_RANDOM_ACCESS_STREAM)?;
        let size = get_value::<u64>(&ras, 6)?;
        if size == 0 || size > MAX_ARTWORK {
            return None;
        }
        let mut is = null_mut();
        // SAFETY: an IStream over the stream, one reference written.
        let is = Com::made(unsafe { CreateStreamOverRandomAccessStream(ras.0, &IID_ISTREAM, &mut is) }, is).ok()?;
        let mut bytes = vec![0u8; size as usize];
        let mut total = 0usize;
        while total < bytes.len() {
            let mut got = 0u32;
            // SAFETY: ISequentialStream::Read (slot 3) into the rest of the buffer.
            let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut c_void, u32, *mut u32) -> Hresult>(is.0, 3)(is.0, bytes.as_mut_ptr().add(total) as *mut c_void, (bytes.len() - total) as u32, &mut got) };
            if hr < 0 || got == 0 {
                break;
            }
            total += got as usize;
        }
        bytes.truncate(total);
        if bytes.is_empty() {
            return None;
        }
        let mut mime = query(&stream, &IID_CONTENT_TYPE).map(|c| get_string(&c, 6)).unwrap_or_default();
        if !mime.starts_with("image/") {
            mime = "image/jpeg".into();
        }
        Some((bytes, mime))
    }
}

/// The FILETIME now.
pub fn file_time_now() -> i64 {
    let mut ft = 0u64;
    // SAFETY: a FILETIME to fill (two DWORDs, low first: a little-endian u64).
    unsafe { GetSystemTimePreciseAsFileTime(&mut ft) };
    ft as i64
}

/// The commands, by their session slot.
#[derive(Clone, Copy, Debug)]
pub enum Command {
    Play = 10,
    Pause = 11,
    Stop = 12,
    Next = 16,
    Previous = 17,
    PlayPause = 20,
}

impl Session {
    /// Whether two are the same session object.
    pub fn same(&self, other: &Session) -> bool {
        let unk = |c: &Com| {
            let mut out = null_mut();
            // SAFETY: QueryInterface for IUnknown: the identity pointer, released below.
            unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(c.0, SLOT_QUERY)(c.0, &IID_IUNKNOWN, &mut out) };
            Com::made(0, out).ok().map(|c| c.0 as usize)
        };
        unk(&self.s) == unk(&other.s)
    }

    /// Registers the timeline, playback and properties events.
    pub fn watch(&mut self, wake: fn()) {
        self.tokens = [subscribe(&self.s, 25, IID_ON_TIMELINE, wake), subscribe(&self.s, 27, IID_ON_PLAYBACK, wake), subscribe(&self.s, 29, IID_ON_PROPERTIES, wake)];
    }

    pub fn read(&self) -> Reading {
        let s = &self.s;
        let mut r = Reading { app_id: get_string(s, 6), ..Default::default() };
        if let Some(info) = get_obj(s, 9) {
            r.status = get_value::<i32>(&info, 7);
            r.playback_type = get_ref::<i32>(&info, 8);
            r.repeat = get_ref::<i32>(&info, 9);
            r.rate = get_ref::<f64>(&info, 10);
            r.shuffle = get_ref::<u8>(&info, 11).map(|b| b != 0);
            if let Some(c) = get_obj(&info, 6) {
                let on = |i| get_value::<u8>(&c, i).is_some_and(|b| b != 0);
                r.controls = Some([on(6), on(7), on(16), on(8), on(12), on(13), on(20), on(17), on(18)]);
            }
        }
        if let Some(tl) = get_obj(s, 8) {
            let t = |i| get_value::<i64>(&tl, i).unwrap_or(0);
            r.timeline = Some((t(6), t(7), t(10), t(11)));
        }
        if let Some(p) = wait_obj(get_obj(s, 7)) {
            let mut props = Properties {
                title: get_string(&p, 6),
                subtitle: get_string(&p, 7),
                album_artist: get_string(&p, 8),
                artist: get_string(&p, 9),
                album: get_string(&p, 10),
                track_number: get_value::<i32>(&p, 11).unwrap_or(0),
                track_count: get_value::<i32>(&p, 13).unwrap_or(0),
                playback_type: get_ref::<i32>(&p, 14),
                thumbnail: get_obj(&p, 15).map(Thumb),
                genres: Vec::new(),
            };
            if let Some(v) = get_obj(&p, 12) {
                let n = get_value::<u32>(&v, 7).unwrap_or(0);
                for i in 0..n {
                    let mut h: Hstring = null_mut();
                    // SAFETY: IVectorView<HSTRING>::GetAt (slot 6).
                    if unsafe { slot::<unsafe extern "system" fn(Obj, u32, *mut Hstring) -> Hresult>(v.0, 6)(v.0, i, &mut h) } >= 0 {
                        props.genres.push(take_string(h));
                    }
                }
            }
            r.props = Some(props);
        }
        r
    }

    /// Asks the session: true when it said yes.
    pub fn command(&self, c: Command) -> bool {
        let Some(op) = get_obj(&self.s, c as usize) else { return false };
        let mut done = 0u8;
        wait_async(&op, &mut done) && done != 0
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsubscribe(&self.s, 26, self.tokens[0]);
        unsubscribe(&self.s, 28, self.tokens[1]);
        unsubscribe(&self.s, 30, self.tokens[2]);
    }
}
