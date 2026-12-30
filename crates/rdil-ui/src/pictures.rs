//! The pictures behind Image elements (the first half of dil_image.cpp): pixels, textures,
//! and when they are let go.
//!
//! Pictures are shared. Two Images naming the same source decode and upload once between
//! them. The decoded pixels are kept beside the texture for the same reason they are
//! uploaded in the first place: on Android the graphics context goes away with the window,
//! and everything in it has to be uploaded again afterwards.
//!
//! What a UI ships with -- a picture among the app's assets, one compiled into the binary
//! -- is few and is kept for the life of the process. What an app finds while it runs -- a
//! file at an absolute path, an `image://` provider's -- is not: a library of covers is as
//! many pictures as there are books. Those are counted (an Image showing one holds it), and
//! when the pixels of the ones nobody shows come to more than a budget (64 MB by default),
//! the least recently shown goes, texture and all. Showing it again decodes it again. A
//! picture that failed to load is forgotten as soon as nobody shows it, so a file that
//! turns up later is tried afresh.
//!
//! **Where the state lives (DECISIONS D25).** The cache is the frame thread's, one for
//! every tree on it, in a `thread_local`. What the decode workers read -- the providers,
//! the URL fetcher, the asset reader, the host's wake -- is the process's, behind locks.
//!
//! PNG, JPEG and GIF are always here. WebP, AVIF and HEIC are opt-in (the `image-webp`,
//! `image-avif` and `image-heic` features, DIL's IMAGE_WEBP, IMAGE_AVIF and IMAGE_HEIC),
//! and a file of a kind this build cannot decode fails saying which word it needs.

use rdil_core::{Arena, Idx};
use rdil_image::frames::{Bytes, FrameReader};
use rdil_image::{ImageKind, image_kind};
use rdil_render::draw::{TextureId, premultiply_rgba};
use rdil_render::gpu;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// What a picture is doing, in the order of its values, which is what a screen reads back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ImageStatus {
    #[default]
    Null = 0,
    Ready = 1,
    Loading = 2,
    Error = 3,
}

/// A picture of the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureId(Idx<Picture>);

impl PictureId {
    /// For a paint signature: which picture, and which use of its slot.
    pub(crate) fn bits(self) -> u64 {
        self.0.to_bits()
    }
}

/// A provider for `source: "image://name/id"`: given the part after the name, RGBA and a
/// size. None is an error the Image reports like any other.
pub type ImageProvider = fn(id: &str) -> Option<(Vec<u8>, i32, i32)>;
/// The same, for a provider that has the picture as a file holds it -- the bytes of a PNG,
/// a JPEG or a GIF -- and would rather not decode it.
pub type ImageBytesProvider = fn(id: &str) -> Option<Vec<u8>>;
/// The same, for a provider that makes the picture at whatever size it is asked for:
/// `want_w` / `want_h` are the Image's sourceSize in pixels, 0 on an axis it does not set.
pub type ImageSizedProvider = fn(id: &str, want_w: i32, want_h: i32) -> Option<(Vec<u8>, i32, i32)>;
/// Pictures from the web: the body of an http:// or https:// URL, or why not. Called on a
/// decode worker.
pub type ImageUrlFetcher = fn(url: &str) -> Result<Vec<u8>, String>;
/// Turns an app's own image source into bytes: an asset inside the APK on Android, a file
/// under the asset root on a desktop. The platform glue's.
pub type AssetReader = fn(path: &str) -> Option<Vec<u8>>;

#[derive(Clone)]
struct Provider {
    name: String,
    kind: ProviderKind,
}

#[derive(Clone, Copy)]
enum ProviderKind {
    Pixels(ImageProvider),
    Bytes(ImageBytesProvider),
    Sized(ImageSizedProvider),
}

/// What the workers read, registered on the frame thread: every touch is under its lock.
struct Shared {
    providers: Vec<Provider>,
    url_fetcher: Option<ImageUrlFetcher>,
    asset_reader: Option<AssetReader>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { providers: Vec::new(), url_fetcher: None, asset_reader: None, wake: None });

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_provider(name: &str, kind: ProviderKind) {
    if name.is_empty() {
        return;
    }
    let mut s = lock(&SHARED);
    // a name has one provider: registering it again replaces it
    match s.providers.iter_mut().find(|p| p.name == name) {
        Some(p) => p.kind = kind,
        None => s.providers.push(Provider { name: name.to_string(), kind }),
    }
}

pub fn add_image_provider(name: &str, f: ImageProvider) {
    set_provider(name, ProviderKind::Pixels(f));
}

pub fn add_image_bytes_provider(name: &str, f: ImageBytesProvider) {
    set_provider(name, ProviderKind::Bytes(f));
}

pub fn add_image_sized_provider(name: &str, f: ImageSizedProvider) {
    set_provider(name, ProviderKind::Sized(f));
}

pub fn set_image_url_fetcher(f: Option<ImageUrlFetcher>) {
    lock(&SHARED).url_fetcher = f;
}

/// What the host's asset reader gives for `path` (the APK's on Android; the paks and asset
/// roots on a desktop): what pictures, sounds and other packed files are read through.
pub fn read_asset(path: &str) -> Option<Vec<u8>> {
    let reader = lock(&SHARED).asset_reader;
    reader.and_then(|r| r(path))
}

pub fn set_asset_reader(f: Option<AssetReader>) {
    lock(&SHARED).asset_reader = f;
}

/// What a decode worker calls when a picture is ready: the host wakes its loop for a frame.
/// With none, an Image that is loading asks for the next frame itself.
pub fn set_host_wake(f: Option<Arc<dyn Fn() + Send + Sync>>) {
    lock(&SHARED).wake = f;
}

pub(crate) fn host_wakes() -> bool {
    lock(&SHARED).wake.is_some()
}

fn wake_host() {
    let w = lock(&SHARED).wake.clone();
    if let Some(w) = w {
        w();
    }
}

/// "image://name/id" -> the provider called `name` (a copy: a worker reads this while the
/// app may be registering another), and the rest.
fn provider_for(source: &str) -> Option<(ProviderKind, String)> {
    let rest = source.strip_prefix("image://").filter(|r| !r.is_empty())?;
    let (name, id) = rest.split_once('/').unwrap_or((rest, ""));
    lock(&SHARED).providers.iter().find(|p| p.name == name).map(|p| (p.kind, id.to_string()))
}

/// What an animation's file weighs in the budget: nothing when it is in the binary.
fn weight(b: &Bytes) -> usize {
    match b {
        Bytes::Static(_) => 0,
        Bytes::Shared(b) => b.len(),
    }
}

/// Whether two holds are of the same bytes: the same place, not the same content.
fn same_bytes(a: &Bytes, b: &Bytes) -> bool {
    match (a, b) {
        (Bytes::Static(x), Bytes::Static(y)) => std::ptr::eq(x.as_ptr(), y.as_ptr()) && x.len() == y.len(),
        (Bytes::Shared(x), Bytes::Shared(y)) => Arc::ptr_eq(x, y),
        _ => false,
    }
}

/// An animation: the pixels are its first frame, and this is the file the AnimatedImages
/// playing it read the rest from. `delays` has one entry a frame.
#[derive(Clone, Debug)]
pub(crate) struct Anim {
    pub(crate) bytes: Bytes,
    pub(crate) kind: ImageKind,
    pub(crate) delays: Vec<i32>,
}

/// What every format comes to: one picture -- and, for an animation an AnimatedImage asked
/// for, the file to read the rest of its frames from.
#[derive(Default)]
struct Decoded {
    rgba: Vec<u8>,
    w: i32,
    h: i32,
    error: String,
    /// an animation of bytes the caller holds: its kind and delays
    anim: Option<(ImageKind, Vec<i32>)>,
    /// ...once the bytes were handed over
    anim_bytes: Option<Bytes>,
}

/// Half, quarter, eighth: what a box filter does exactly and cheaply. Anything a JPEG could
/// shrink while decoding is already smaller by the time it gets here. A size of 0 on one
/// axis leaves that axis unasked. An animation is not shrunk: its frames have to stay the
/// size of the canvas they are composed on.
fn shrink_to(d: &mut Decoded, max_w: i32, max_h: i32) {
    if (max_w <= 0 && max_h <= 0) || d.w <= 0 || d.h <= 0 || d.anim.is_some() || d.rgba.len() != d.w as usize * d.h as usize * 4 {
        return;
    }
    let mut shift = 0;
    while shift < 4 && (max_w <= 0 || (d.w >> (shift + 1)) >= max_w) && (max_h <= 0 || (d.h >> (shift + 1)) >= max_h) {
        shift += 1;
    }
    if shift == 0 {
        return;
    }
    let n = 1usize << shift;
    let (ow, oh) = ((d.w >> shift) as usize, (d.h >> shift) as usize);
    if ow == 0 || oh == 0 {
        return;
    }
    // The colour weighted by alpha, as averaging premultiplied pixels comes to: averaged
    // straight, a white pixel beside a transparent black one came out grey at half alpha
    // -- a dark ring round every picture shrunk to its sourceSize.
    let w = d.w as usize;
    let mut out = vec![0u8; ow * oh * 4];
    for y in 0..oh {
        for x in 0..ow {
            let (mut sum, mut alpha) = ([0u32; 3], 0u32);
            for sy in 0..n {
                for sx in 0..n {
                    let p = &d.rgba[((y * n + sy) * w + (x * n + sx)) * 4..][..4];
                    for k in 0..3 {
                        sum[k] += p[k] as u32 * p[3] as u32;
                    }
                    alpha += p[3] as u32;
                }
            }
            let o = &mut out[(y * ow + x) * 4..][..4];
            for k in 0..3 {
                o[k] = (sum[k] + alpha / 2).checked_div(alpha).unwrap_or(0) as u8;
            }
            o[3] = ((alpha + (n * n / 2) as u32) / (n * n) as u32) as u8;
        }
    }
    d.rgba = out;
    d.w = ow as i32;
    d.h = oh as i32;
}

/// The feature a kind of picture needs, for one this build cannot decode.
fn needs_word(k: ImageKind) -> &'static str {
    match k {
        ImageKind::Webp => "a WebP needs IMAGE_WEBP in dil_app()",
        ImageKind::Avif => "an AVIF needs IMAGE_AVIF in dil_app()",
        ImageKind::Heic => "a HEIC needs IMAGE_HEIC in dil_app()",
        _ => "not a picture DIL can read",
    }
}

/// The frames of a kind that animates, read from `data`, when this build decodes that kind.
pub(crate) fn open_frames(kind: ImageKind, data: &[u8]) -> Result<Box<dyn FrameReader + '_>, String> {
    match kind {
        ImageKind::Gif => rdil_image::gif::open_gif(data),
        #[cfg(feature = "image-webp")]
        ImageKind::Webp => rdil_image::webp::open_webp(data),
        #[cfg(feature = "image-avif")]
        ImageKind::Avif => rdil_image::avif::open_avif(data),
        _ => Err(needs_word(kind).to_string()),
    }
}

/// ...and from bytes the reader holds itself: an AnimatedImage's, which the decode workers
/// move on.
fn open_frames_owned(kind: ImageKind, data: Bytes) -> Result<Box<dyn FrameReader + Send>, String> {
    match kind {
        ImageKind::Gif => rdil_image::gif::open_gif_owned(data),
        #[cfg(feature = "image-webp")]
        ImageKind::Webp => rdil_image::webp::open_webp_owned(data),
        #[cfg(feature = "image-avif")]
        ImageKind::Avif => rdil_image::avif::open_avif_owned(data),
        _ => Err(needs_word(kind).to_string()),
    }
}

fn animates(kind: ImageKind) -> bool {
    kind == ImageKind::Gif || (cfg!(feature = "image-avif") && kind == ImageKind::Avif) || (cfg!(feature = "image-webp") && kind == ImageKind::Webp)
}

fn take_pixels(out: &mut Decoded, r: Result<rdil_image::png::Decoded, String>) -> bool {
    match r {
        Ok(d) => {
            (out.rgba, out.w, out.h) = (d.rgba, d.width, d.height);
            true
        }
        Err(e) => {
            out.error = e;
            false
        }
    }
}

/// Whatever the bytes are, told apart by what they start with. For an AnimatedImage
/// (`all_frames`) an animation comes back as its first frame and what it takes to read the
/// rest.
fn decode_any(data: &[u8], out: &mut Decoded, max_w: i32, max_h: i32, all_frames: bool) -> bool {
    let _t = rdil_core::trace::scope("decode picture"); // on a worker
    let kind = image_kind(data);
    if all_frames && animates(kind) {
        let first = open_frames(kind, data).and_then(|mut r| {
            r.next()?;
            let (w, h) = (r.width(), r.height());
            let rgba = r.canvas()[..w as usize * h as usize * 4].to_vec();
            let delays = if r.frame_count() > 1 { (0..r.frame_count()).map(|i| r.delay_ms(i)).collect() } else { Vec::new() };
            Ok((rgba, w, h, delays))
        });
        return match first {
            Ok((rgba, w, h, delays)) => {
                (out.rgba, out.w, out.h) = (rgba, w, h);
                if !delays.is_empty() {
                    out.anim = Some((kind, delays));
                }
                true
            }
            Err(e) => {
                out.error = if e.is_empty() { "an animation that does not decode".to_string() } else { e };
                false
            }
        };
    }
    let ok = match kind {
        ImageKind::Jpeg => take_pixels(out, rdil_image::jpeg::decode_jpeg(data, max_w, max_h)),
        // a still Image shows the first frame, and reads no further
        ImageKind::Gif => match rdil_image::gif::decode_gif(data, 1) {
            Ok(mut g) if !g.frames.is_empty() => {
                (out.rgba, out.w, out.h) = (std::mem::take(&mut g.frames[0].rgba), g.width, g.height);
                true
            }
            Ok(_) => false,
            Err(e) => {
                out.error = e;
                false
            }
        },
        #[cfg(feature = "image-webp")]
        ImageKind::Webp => take_pixels(out, rdil_image::webp::decode_webp(data)),
        #[cfg(feature = "image-avif")]
        ImageKind::Avif => take_pixels(out, rdil_image::avif::decode_avif(data)),
        #[cfg(feature = "image-heic")]
        ImageKind::Heic => take_pixels(out, rdil_image::heic::decode_heic(data)),
        ImageKind::Webp | ImageKind::Avif | ImageKind::Heic => {
            out.error = needs_word(kind).to_string();
            false
        }
        _ => {
            let ok = take_pixels(out, rdil_image::png::decode_png(data));
            if !ok && out.error.is_empty() {
                out.error = "not a picture DIL can read".to_string();
            }
            ok
        }
    };
    if !ok {
        return false;
    }
    shrink_to(out, max_w, max_h);
    true
}

/// Any still picture rdil reads, told apart by its first bytes, as an Image's source is.
/// Shrunk by halves toward `max_w` x `max_h` (0: that side unasked; a JPEG while it is
/// decoded), so it can come out up to twice the size asked. Safe on any thread.
pub fn decode_image_bytes(data: &[u8], max_w: i32, max_h: i32) -> Result<(Vec<u8>, i32, i32), String> {
    if data.is_empty() {
        return Err("no bytes".to_string());
    }
    let mut d = Decoded::default();
    if !decode_any(data, &mut d, max_w, max_h, false) {
        return Err(if d.error.is_empty() { "not a picture DIL can read".to_string() } else { d.error });
    }
    Ok((d.rgba, d.w, d.h))
}

/// A path or a `file://` URL as a path (DIL's local_path_of): a URL's escapes undone,
/// anything else as it is.
pub fn local_path(s: &str) -> String {
    match s.strip_prefix("file://") {
        Some(rest) => local_path_of(rest),
        None => s.to_string(),
    }
}

/// A source that is a file somewhere on the device rather than in the app: an absolute
/// path, or a `file://` URL (percent-escapes undone). Both spellings of Windows' too.
fn external_path(s: &str) -> Option<String> {
    if let Some(rest) = s.strip_prefix("file://") {
        let p = local_path_of(rest);
        return if p.is_empty() { None } else { Some(p) };
    }
    let b = s.as_bytes();
    let unc = b.len() >= 2 && b[0] == b'\\' && b[1] == b'\\';
    let drive = b.len() >= 3 && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\') && b[0].is_ascii_alphabetic();
    if b.first() == Some(&b'/') || unc || drive { Some(s.to_string()) } else { None }
}

/// What follows `file://` as a path: the escapes undone, a host of `localhost` or none
/// dropped, and `/C:/x` read as `C:/x`.
pub(crate) fn local_path_of(rest: &str) -> String {
    let rest = rest.strip_prefix("localhost").filter(|r| r.starts_with('/')).unwrap_or(rest);
    let b = rest.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let hex = |c: u8| (c as char).to_digit(16);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    let mut p = String::from_utf8_lossy(&out).into_owned();
    // "/C:/x" is "C:/x" on Windows
    if cfg!(windows) && p.len() >= 3 && p.as_bytes()[0] == b'/' && p.as_bytes()[2] == b':' {
        p.remove(0);
    }
    p
}

/// A picture on the web: fetched by the installed ImageUrlFetcher.
fn is_web_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

/// Found while running, so it may be dropped and found again: a file outside the app, an
/// app's provider, or a picture on the web.
pub(crate) fn is_runtime_source(s: &str) -> bool {
    s.starts_with("image://") || is_web_url(s) || external_path(s).is_some()
}

fn read_file(path: &str) -> Option<Vec<u8>> {
    // a gigabyte is not a picture
    let len = std::fs::metadata(path).ok()?.len();
    if len == 0 || len >= 1 << 30 {
        return None;
    }
    std::fs::read(path).ok().filter(|b| !b.is_empty())
}

/// The bytes `out` was decoded from were a temporary: if they are an animation's, the
/// picture keeps them, without a copy.
fn keep_animation(bytes: Vec<u8>, out: &mut Decoded) {
    if out.anim.is_some() {
        out.anim_bytes = Some(Bytes::Shared(Arc::new(bytes)));
    }
}

fn check_size(out: &mut Decoded) -> bool {
    if out.w < 0 || out.h < 0 || out.rgba.len() != out.w as usize * out.h as usize * 4 {
        out.rgba.clear();
        out.error = "the provider returned a size its pixels do not match".to_string();
        return false;
    }
    true
}

/// Read and decode, wherever the bytes come from. Runs on a worker thread when the Image
/// asked for that, so it touches nothing but what it was handed.
fn load_now(source: &str, max_w: i32, max_h: i32, all_frames: bool, out: &mut Decoded) {
    if let Some((p, id)) = provider_for(source) {
        match p {
            // the picture as a file holds it: decoded here, and shrunk while it is decoded
            // if it is a JPEG, like any other
            ProviderKind::Bytes(f) => match f(&id).filter(|b| !b.is_empty()) {
                Some(bytes) => {
                    decode_any(&bytes, out, max_w, max_h, all_frames);
                    keep_animation(bytes, out);
                }
                None => out.error = "the provider had nothing for it".to_string(),
            },
            // made at the size asked for: used as it comes
            ProviderKind::Sized(f) => match f(&id, max_w, max_h) {
                Some((rgba, w, h)) => {
                    (out.rgba, out.w, out.h) = (rgba, w, h);
                    check_size(out);
                }
                None => out.error = "the provider had nothing for it".to_string(),
            },
            ProviderKind::Pixels(f) => match f(&id) {
                Some((rgba, w, h)) => {
                    (out.rgba, out.w, out.h) = (rgba, w, h);
                    if check_size(out) {
                        shrink_to(out, max_w, max_h);
                    }
                }
                None => out.error = "the provider had nothing for it".to_string(),
            },
        }
        return;
    }
    if source.starts_with("image://") {
        out.error = "no image provider has that name".to_string();
        return;
    }
    let bytes = if is_web_url(source) {
        let Some(fetch) = lock(&SHARED).url_fetcher else {
            out.error = "a web picture needs dil::net::enable_image_urls()".to_string();
            return;
        };
        match fetch(source) {
            Ok(b) if !b.is_empty() => b,
            Ok(_) => {
                out.error = "the server sent nothing".to_string();
                return;
            }
            Err(why) => {
                out.error = if why.is_empty() { "the server sent nothing".to_string() } else { why };
                return;
            }
        }
    } else if let Some(path) = external_path(source) {
        match read_file(&path) {
            Some(b) => b,
            None => {
                out.error = "there is no such file".to_string();
                return;
            }
        }
    } else {
        let reader = lock(&SHARED).asset_reader;
        match reader.and_then(|r| r(source)).filter(|b| !b.is_empty()) {
            Some(b) => b,
            None => {
                out.error = "there is no such image".to_string();
                return;
            }
        }
    };
    decode_any(&bytes, out, max_w, max_h, all_frames);
    keep_animation(bytes, out);
}

// ---- the decode pool ----
//
// Asynchronous pictures are decoded by a few workers rather than a thread each: a grid
// flung past a thousand covers would otherwise start a thousand decodes at once, every
// one holding its file and its pixels. min(4, cores - 1) workers, at least one, started as
// the queue needs them and gone after half a minute idle. Jobs run in the order asked; one
// whose picture nobody holds any more by the time it comes up is skipped.

enum JobInput {
    Source(String),
    Bytes(&'static [u8]),
}

/// One decode: what the pool is to do, set on the frame thread before the job is queued,
/// and where the worker leaves what came of it before it flips `done`.
struct Job {
    input: JobInput,
    mw: i32,
    mh: i32,
    frames: bool,
    done: AtomicBool,
    /// Nobody holds it any more: a worker that has not started on it yet skips the decode
    /// (and says so) rather than spend the time and the memory on a picture no one will
    /// show.
    abandoned: AtomicBool,
    out: Mutex<JobOut>,
}

#[derive(Default)]
struct JobOut {
    skipped: bool,
    decoded: Option<Decoded>,
}

/// What a worker is handed: a picture to decode, or an animation's reader to move on.
enum Work {
    Decode(Arc<Job>),
    Frame(Arc<PlayerShared>),
}

struct Pool {
    queue: VecDeque<Work>,
    workers: i32,
    idle: i32,
}

static POOL: Mutex<Pool> = Mutex::new(Pool { queue: VecDeque::new(), workers: 0, idle: 0 });
static WORK: Condvar = Condvar::new();

fn decode_workers_limit() -> i32 {
    let cores = rdil_sys::cpu_count() as i32;
    (if cores > 1 { cores - 1 } else { 1 }).min(4)
}

fn run_job(job: &Job) {
    if job.abandoned.load(Ordering::Relaxed) {
        lock(&job.out).skipped = true;
    } else {
        let mut d = Decoded::default();
        match &job.input {
            JobInput::Bytes(b) => {
                decode_any(b, &mut d, job.mw, job.mh, job.frames);
                if d.anim.is_some() {
                    d.anim_bytes = Some(Bytes::Static(b));
                }
            }
            JobInput::Source(s) => load_now(s, job.mw, job.mh, job.frames, &mut d),
        }
        lock(&job.out).decoded = Some(d);
    }
    job.done.store(true, Ordering::Release);
    wake_host(); // the next frame takes it, or sweeps it
}

fn decode_worker() {
    let mut pool = lock(&POOL);
    loop {
        while pool.queue.is_empty() {
            pool.idle += 1;
            let (p, timed_out) = WORK.wait_timeout_while(pool, std::time::Duration::from_secs(30), |p| p.queue.is_empty()).unwrap_or_else(|e| e.into_inner());
            pool = p;
            pool.idle -= 1;
            if timed_out.timed_out() && pool.queue.is_empty() {
                pool.workers -= 1;
                return;
            }
        }
        let Some(work) = pool.queue.pop_front() else { continue };
        drop(pool);
        match &work {
            Work::Decode(job) => run_job(job),
            Work::Frame(p) => run_frame(p),
        }
        drop(work); // outside the lock: it may be the last owner
        pool = lock(&POOL);
    }
}

/// For a harness: returns once nothing is waiting to be decoded or being decoded, so that
/// the frame a background load lands on does not depend on how fast the machine was.
pub fn wait_for_decodes() {
    loop {
        {
            let pool = lock(&POOL);
            if pool.queue.is_empty() && pool.idle == pool.workers {
                return;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn enqueue(work: Work) {
    let spawn = {
        let mut pool = lock(&POOL);
        pool.queue.push_back(work);
        let spawn = pool.queue.len() > pool.idle as usize && pool.workers < decode_workers_limit();
        if spawn {
            pool.workers += 1;
        }
        spawn
    };
    WORK.notify_one();
    if spawn && std::thread::Builder::new().name("rdil-decode".to_string()).spawn(decode_worker).is_err() {
        // no thread to be had: the next enqueue tries again, and the workers there are
        // take the queue meanwhile
        let mut pool = lock(&POOL);
        pool.workers -= 1;
        // ...and where there are none at all and never will be -- a device with no threads --
        // the work is done here and now, by whoever asked for it
        while pool.workers == 0 {
            let Some(work) = pool.queue.pop_front() else { break };
            drop(pool);
            match &work {
                Work::Decode(job) => run_job(job),
                Work::Frame(p) => run_frame(p),
            }
            drop(work);
            pool = lock(&POOL);
        }
    }
}

// ---- playing an animation ----
//
// Each AnimatedImage has one of these once its picture turns out to have more than one
// frame: a reader over the picture's bytes, and the texture its frames go into. The reader
// is the decode worker's while `busy` -- it is moving on to frame `want` -- and the frame
// thread's otherwise, which then uploads its canvas. The worker is always asked for the
// frame after the one shown, as soon as that one is up, so it is ready by the time it is
// due.

struct PlayerShared {
    busy: AtomicBool,
    /// the worker's while `busy`; the frame thread's otherwise
    state: Mutex<PlayerState>,
}

struct PlayerState {
    reader: Option<Box<dyn FrameReader + Send>>,
    /// the frame asked of the worker
    want: i32,
    failed: bool,
    error: String,
}

pub(crate) struct FramePlayer {
    shared: Arc<PlayerShared>,
    /// the picture it was made for, and the bytes that picture had then
    from: PictureId,
    from_bytes: Bytes,
    /// the failure has been logged
    told: bool,
    id: TextureId,
    generation: i32,
    /// the frame `id` holds
    shown: i32,
}

fn run_frame(p: &PlayerShared) {
    {
        let mut st = lock(&p.state);
        let want = st.want;
        let moved = match st.reader.as_mut() {
            Some(r) => r.seek(want),
            None => Err(String::new()),
        };
        if let Err(why) = moved {
            st.failed = true;
            st.error = if why.is_empty() { "a frame that does not decode".to_string() } else { why };
        }
    }
    p.busy.store(false, Ordering::Release);
    wake_host(); // the frame it was asked for is ready
}

impl FramePlayer {
    pub(crate) fn busy(&self) -> bool {
        self.shared.busy.load(Ordering::Acquire)
    }

    /// Whether it has a frame up in a texture this context still has.
    pub(crate) fn texture(&self) -> Option<TextureId> {
        (self.shown >= 0 && self.id != 0 && self.generation == gpu::generation()).then_some(self.id)
    }

    pub(crate) fn shown(&self) -> i32 {
        self.shown
    }

    /// The frame its reader holds (-1 before the first). Not while busy.
    pub(crate) fn have(&self) -> i32 {
        lock(&self.shared.state).reader.as_ref().map_or(-1, |r| r.index())
    }

    /// The reader could not be opened, or a frame did not decode: said once.
    pub(crate) fn failure(&mut self) -> Option<Option<String>> {
        let st = lock(&self.shared.state);
        if !st.failed {
            return None;
        }
        let first = !std::mem::replace(&mut self.told, true);
        Some(first.then(|| st.error.clone()))
    }

    /// Asks the worker to move the reader on to frame `i`. Only while it is not busy.
    pub(crate) fn request(&self, i: i32) {
        lock(&self.shared.state).want = i;
        self.shared.busy.store(true, Ordering::Relaxed);
        enqueue(Work::Frame(self.shared.clone()));
    }
}

// ---- what a picture is ----

pub(crate) struct Picture {
    key: String,
    // Exactly one of these holds the still picture's pixels: `borrowed` for an image the
    // compiler decoded at build time, whose RGBA is already in the binary and needs no
    // copy, and `owned` for anything decoded while running.
    borrowed: Option<&'static [u8]>,
    owned: Vec<u8>,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) anim: Option<Anim>,
    pub(crate) id: TextureId,
    /// the graphics generation `id` was made in
    pub(crate) generation: i32,
    /// A still found while running keeps no copy of its pixels once they are a texture. If
    /// the texture goes with the graphics context, the picture is decoded again from where
    /// it came from (`reloading`), at the size it had, and is not laid out again or seen to
    /// load meanwhile.
    cpu_dropped: bool,
    pub(crate) reloading: bool,
    /// Decoded but not uploaded yet: this frame's uploads were spent. Its item paints
    /// again each frame until it is.
    pub(crate) upload_wait: bool,
    /// Decoded on a worker: its upload may wait a frame. One loaded synchronously is wanted
    /// at once, and is not.
    paced: bool,
    pub(crate) status: ImageStatus,
    /// The decode on a worker, when one was queued: nothing drops the picture while it is
    /// queued or running (release and sweep wait for `done`).
    job: Option<Arc<Job>>,
    taken: bool,
    // what it was read from and how, kept for decoding it again
    job_source: String,
    job_bytes: Option<&'static [u8]>,
    job_mw: i32,
    job_mh: i32,
    job_frames: bool,
    // Who holds it, and whether it may be let go. `evictable` is for a picture found while
    // running; one that shipped with the app is never dropped. `refs` is the Images
    // showing it. `bytes` is what its pixels come to, counted once it is ready.
    refs: i32,
    evictable: bool,
    counted: bool,
    bytes: usize,
    last_use: u64,
    // Its place among the pictures nobody shows (lru_push/lru_unlink): what trim() takes
    // from, oldest first.
    lru_prev: Option<PictureId>,
    lru_next: Option<PictureId>,
    in_lru: bool,
}

impl Picture {
    fn new(key: &str, evictable: bool) -> Picture {
        Picture { key: key.to_string(), borrowed: None, owned: Vec::new(), width: 0, height: 0, anim: None, id: 0, generation: 0, cpu_dropped: false, reloading: false, upload_wait: false, paced: false, status: ImageStatus::Null, job: None, taken: false, job_source: String::new(), job_bytes: None, job_mw: 0, job_mh: 0, job_frames: false, refs: 0, evictable, counted: false, bytes: 0, last_use: 0, lru_prev: None, lru_next: None, in_lru: false }
    }
    fn done(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.done.load(Ordering::Acquire))
    }
    fn abandon(&self, yes: bool) {
        if let Some(j) = &self.job {
            j.abandoned.store(yes, Ordering::Relaxed);
        }
    }
}

/// The frame thread's pictures.
pub(crate) struct Pictures {
    arena: Arena<Picture>,
    /// the same pictures by key: the first under a key is the one found
    by_key: rdil_core::vecmap::VecMap<String, PictureId>,
    /// pixel bytes of pictures nobody shows
    budget: usize,
    /// pixel bytes of every evictable one
    used: usize,
    clock: u64,
    /// an unheld picture was still decoding
    sweep: bool,
    /// Sources whose bytes were handed in ([`Pictures::put_bytes`]): (source, the file).
    put: Vec<(String, Vec<u8>)>,
    /// Textures of pictures that were dropped, to be freed at the next frame: the graphics
    /// context is only known to be current then, and a picture can be dropped from
    /// anywhere.
    doomed: Vec<(TextureId, i32)>,
    upload_frame: u64,
    upload_bytes: usize,
    /// moved when a picture landed: every tree is laid out again by it
    revision: u32,
    premul: Vec<u8>,
    /// The pictures nobody shows, in the order they were let go: the head is the one let
    /// go longest ago. release() puts a picture at the tail, retain() and drop_picture()
    /// take it out. trim() used to find them by a walk of the whole cache and a sort, for
    /// every picture that landed while the cache stood at its budget -- which a library
    /// scrolled through always does (review 2026-12-11 A9).
    lru_head: Option<PictureId>,
    lru_tail: Option<PictureId>,
}

/// Uploads are paced: a frame takes pictures up to this many bytes (always at least one, so
/// a large one still goes), and the rest wait for the next frames. A grid scrolled fast has
/// a row of thumbnails land at once, and seven of them in one frame were a dropped frame or
/// two. Bytes, not the time the upload call takes: a GL driver copies the pixels when they
/// are first drawn, not in the call.
const UPLOAD_BUDGET: usize = 3 << 19; // 1.5 MB: three or four grid thumbnails

thread_local! {
    static PICTURES: RefCell<Pictures> = RefCell::new(Pictures { arena: Arena::new(), by_key: rdil_core::vecmap::VecMap::new(), budget: 64 << 20, used: 0, clock: 0, sweep: false, put: Vec::new(), doomed: Vec::new(), upload_frame: u64::MAX, upload_bytes: 0, revision: 0, premul: Vec::new(), lru_head: None, lru_tail: None });
}

pub(crate) fn with<R>(f: impl FnOnce(&mut Pictures) -> R) -> R {
    PICTURES.with(|p| f(&mut p.borrow_mut()))
}

// Set by the first picture made (Pictures::add): an app that shows none has no
// after_frame() in it (D71).
rdil_core::optional!(Pictures);

/// Once a frame is built (Cx::end_drawn_frame), on the frame thread: what an Image's tick
/// does as well, for when no Image is left to tick -- a grid of pictures left for a page
/// with none, or every unheld picture let go on a memory warning, kept their textures
/// until some Image ticked again (review 2026-12-11 B2; DIL's after_frame(), which a
/// frame-shown hook runs there).
#[inline(always)]
pub(crate) fn after_frame() {
    if <Pictures as rdil_core::used::Optional>::used().on() {
        after_frame_made();
    }
}

fn after_frame_made() {
    with(|p| {
        p.flush_doomed();
        p.sweep();
    });
}

/// What a picture is cached under: its source and the size asked of it, whole.
pub(crate) fn cache_key(source: &str, mw: i32, mh: i32, frames: bool) -> String {
    format!("{source}|{mw}|{mh}|{}", frames as i32)
}

/// Every pixel's alpha 255.
fn all_opaque(px: &[u8]) -> bool {
    px.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

/// How a picture is to be decoded while running.
pub(crate) struct LoadAsk<'a> {
    pub(crate) source: &'a str,
    pub(crate) mw: i32,
    pub(crate) mh: i32,
    pub(crate) frames: bool,
    pub(crate) asynchronous: bool,
}

impl Pictures {
    pub(crate) fn get(&self, t: PictureId) -> Option<&Picture> {
        self.arena.get(t.0)
    }

    /// The bytes of a picture file, to be shown under `source` (D44: the clipboard's, as
    /// `image://clipboard/N`). Only the newest under the part before the last '/' is kept:
    /// an older one stays shown by who has it, and is not found again once let go.
    pub(crate) fn put_bytes(&mut self, source: &str, bytes: Vec<u8>) {
        let group = source.rfind('/').map_or(source, |i| &source[..=i]);
        self.put.retain(|p| !p.0.starts_with(group));
        self.put.push((source.to_string(), bytes));
    }

    pub(crate) fn find(&self, key: &str) -> Option<PictureId> {
        self.by_key.get(key).copied()
    }

    fn add(&mut self, key: &str, evictable: bool) -> PictureId {
        <Pictures as rdil_core::used::Optional>::used().set(); // after_frame() has work from now on
        let t = PictureId(self.arena.insert(Picture::new(key, evictable)));
        if self.by_key.get(key).is_none() {
            self.by_key.insert(key.to_string(), t);
        }
        t
    }

    /// How many frames a ready picture has: 1 for a still, 0 while nothing is loaded.
    pub(crate) fn frame_count(&self, t: PictureId) -> i32 {
        match self.arena.get(t.0) {
            Some(p) if p.status == ImageStatus::Ready => p.anim.as_ref().map_or(1, |a| a.delays.len() as i32),
            _ => 0,
        }
    }

    pub(crate) fn frame_delay(&self, t: PictureId, i: i32) -> i32 {
        self.arena.get(t.0).and_then(|p| p.anim.as_ref()).and_then(|a| a.delays.get(i as usize).copied()).unwrap_or(100)
    }

    /// Whether `player` still plays picture `t` as it is now.
    pub(crate) fn player_fits(&self, player: &FramePlayer, t: PictureId) -> bool {
        player.from == t && self.arena.get(t.0).and_then(|p| p.anim.as_ref()).is_some_and(|a| same_bytes(&a.bytes, &player.from_bytes))
    }

    /// A reader of its own over the picture's file. None for a picture that is no
    /// animation.
    pub(crate) fn open_player(&self, t: PictureId) -> Option<FramePlayer> {
        let a = self.arena.get(t.0)?.anim.as_ref()?;
        let (reader, failed, error) = match open_frames_owned(a.kind, a.bytes.clone()) {
            Ok(r) => (Some(r), false, String::new()),
            Err(e) => (None, true, e),
        };
        let shared = Arc::new(PlayerShared { busy: AtomicBool::new(false), state: Mutex::new(PlayerState { reader, want: -1, failed, error }) });
        Some(FramePlayer { shared, from: t, from_bytes: a.bytes.clone(), told: false, id: 0, generation: 0, shown: -1 })
    }

    /// Lets go of a player: its texture at the next frame, the rest once a worker still
    /// moving it on is done with it.
    pub(crate) fn let_go(&mut self, player: FramePlayer) {
        if player.id != 0 {
            self.doomed.push((player.id, player.generation));
        }
    }

    /// The frame the player's reader holds, into the player's own texture.
    pub(crate) fn upload_player(&mut self, player: &mut FramePlayer) {
        let st = lock(&player.shared.state);
        let Some(r) = st.reader.as_ref() else { return };
        let (w, h) = (r.width(), r.height());
        let n = w.max(0) as usize * h.max(0) as usize * 4;
        let canvas = r.canvas();
        if canvas.len() < n || n == 0 {
            return;
        }
        let px: &[u8] = if all_opaque(&canvas[..n]) {
            &canvas[..n]
        } else {
            self.premul.resize(n, 0);
            premultiply_rgba(&canvas[..n], &mut self.premul);
            &self.premul
        };
        if player.id != 0 && player.generation == gpu::generation() {
            // the same texture, another frame: a sub-image rather than a new name
            gpu::update_texture(player.id, 0, 0, w, h, gpu::Format::Rgba8, px);
        } else {
            player.id = gpu::create_texture(w, h, gpu::Format::Rgba8, Some(px));
            player.generation = gpu::generation();
        }
        player.shown = r.index();
    }

    /// The key a picture is cached under, for a message.
    pub(crate) fn key(&self, t: PictureId) -> String {
        self.arena.get(t.0).map_or(String::new(), |p| p.key.clone())
    }

    pub(crate) fn revision(&self) -> u32 {
        self.revision
    }

    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    // ---- holding and letting go ----

    pub(crate) fn flush_doomed(&mut self) {
        for (id, generation) in self.doomed.drain(..) {
            // a lost context took it already
            if generation == gpu::generation() {
                gpu::destroy_texture(id);
            }
        }
    }

    fn lru_unlink(&mut self, t: PictureId) {
        let Some(p) = self.arena.get_mut(t.0) else { return };
        if !std::mem::take(&mut p.in_lru) {
            return;
        }
        let (prev, next) = (p.lru_prev.take(), p.lru_next.take());
        match prev.and_then(|q| self.arena.get_mut(q.0)) {
            Some(q) => q.lru_next = next,
            None => self.lru_head = next,
        }
        match next.and_then(|q| self.arena.get_mut(q.0)) {
            Some(q) => q.lru_prev = prev,
            None => self.lru_tail = prev,
        }
    }

    fn lru_push(&mut self, t: PictureId) {
        let tail = self.lru_tail;
        let Some(p) = self.arena.get_mut(t.0) else { return };
        if p.in_lru {
            return;
        }
        (p.lru_prev, p.lru_next, p.in_lru) = (tail, None, true);
        match tail.and_then(|q| self.arena.get_mut(q.0)) {
            Some(q) => q.lru_next = Some(t),
            None => self.lru_head = Some(t),
        }
        self.lru_tail = Some(t);
    }

    fn drop_picture(&mut self, t: PictureId) {
        self.lru_unlink(t);
        let Some(p) = self.arena.remove(t.0) else { return };
        if p.id != 0 {
            self.doomed.push((p.id, p.generation));
        }
        if p.counted {
            self.used -= p.bytes;
        }
        if self.by_key.get(&p.key) == Some(&t) {
            self.by_key.remove(&p.key);
        }
    }

    /// Over budget: the pictures nobody shows, least recently used first, until it fits or
    /// there are none left. What is shown is never dropped, so a screen with more on it
    /// than the budget holds simply goes over.
    fn trim(&mut self) {
        let mut at = self.lru_head;
        while let Some(t) = at {
            if self.used <= self.budget {
                return;
            }
            let Some(p) = self.arena.get(t.0) else { return };
            at = p.lru_next;
            // Not one being decoded again: its worker holds it. Nor one whose pixels are
            // not in yet, which weighs nothing.
            if p.evictable && p.counted && p.refs <= 0 && p.status != ImageStatus::Loading {
                self.drop_picture(t);
            }
        }
    }

    /// The system asks for memory back: every picture nobody shows goes, whatever the
    /// budget says. What is shown stays; the budget is untouched.
    fn release_unused(&mut self) {
        let kept = std::mem::replace(&mut self.budget, 0);
        self.trim();
        self.budget = kept;
    }

    /// Unheld pictures that will never be used: a decode that finished after its Image went
    /// away, its pixels still waiting to be picked up.
    pub(crate) fn sweep(&mut self) {
        if !self.sweep {
            return;
        }
        self.sweep = false;
        let mut dead = Vec::new();
        for (i, p) in self.arena.iter() {
            if !p.evictable || p.refs > 0 || p.status != ImageStatus::Loading || p.taken {
                continue;
            }
            if p.done() {
                dead.push(PictureId(i));
            } else {
                self.sweep = true; // the worker is still writing into it
            }
        }
        for t in dead {
            self.drop_picture(t);
        }
    }

    pub(crate) fn retain(&mut self, t: PictureId) {
        self.clock += 1;
        let clock = self.clock;
        self.lru_unlink(t);
        if let Some(p) = self.arena.get_mut(t.0) {
            p.refs += 1;
            p.last_use = clock;
            p.abandon(false); // wanted again, if it was queued
        }
    }

    pub(crate) fn release(&mut self, t: PictureId) {
        let Some(p) = self.arena.get_mut(t.0) else { return };
        p.refs -= 1;
        if p.refs > 0 {
            return;
        }
        self.clock += 1;
        p.last_use = self.clock;
        if !p.evictable {
            return;
        }
        self.lru_push(t);
        let Some(p) = self.arena.get_mut(t.0) else { return };
        if p.status == ImageStatus::Error {
            self.drop_picture(t); // nobody has it: try afresh next time
            return;
        }
        if p.status == ImageStatus::Loading && !p.taken {
            if p.done() {
                self.drop_picture(t);
            } else {
                self.sweep = true; // its worker still holds it
                p.abandon(true); // and need not start
            }
            return;
        }
        self.trim();
    }

    /// Its pixels are in: what they weigh, and whether that is over budget.
    fn note_ready(&mut self, t: PictureId) {
        let Some(p) = self.arena.get_mut(t.0) else { return };
        // decoded again: the file may have changed size since
        if p.counted {
            self.used -= p.bytes;
        }
        p.bytes = p.owned.len() + p.anim.as_ref().map_or(0, |a| weight(&a.bytes));
        p.counted = p.evictable;
        if p.counted {
            self.used += p.bytes;
        }
        self.trim();
    }

    /// A picture that could not be loaded is remembered as failed, so the message is
    /// printed once rather than every frame.
    fn fail(&mut self, t: PictureId, what: &str, why: &str) {
        if let Some(p) = self.arena.get_mut(t.0) {
            p.status = ImageStatus::Error;
        }
        rdil_core::log::error("dil", &format!("{what}: {why}"));
    }

    fn take(&mut self, t: PictureId, d: Decoded) {
        let Some(p) = self.arena.get_mut(t.0) else { return };
        p.owned = d.rgba;
        (p.width, p.height) = (d.w, d.h);
        p.anim = match (d.anim, d.anim_bytes) {
            (Some((kind, delays)), Some(bytes)) => Some(Anim { bytes, kind, delays }),
            _ => None,
        };
        p.status = ImageStatus::Ready;
        p.id = 0; // whatever was there belonged to another picture
        self.note_ready(t);
    }

    /// Queues the decode `t` already describes.
    fn enqueue_decode(&mut self, t: PictureId) {
        let Some(p) = self.arena.get_mut(t.0) else { return };
        p.paced = true; // decoded on a worker: its upload may wait its turn
        let input = match p.job_bytes {
            Some(b) => JobInput::Bytes(b),
            None => JobInput::Source(p.job_source.clone()),
        };
        let job = Arc::new(Job { input, mw: p.job_mw, mh: p.job_mh, frames: p.job_frames, done: AtomicBool::new(false), abandoned: AtomicBool::new(false), out: Mutex::new(JobOut::default()) });
        p.job = Some(job.clone());
        enqueue(Work::Decode(job));
    }

    // ---- finding what an Image names ----

    /// A literal source: the compiler already read the file, so there is nothing to find
    /// and nothing that can fail but the decoding. `rgba` gives the size when the bytes are
    /// pixels already. The picture comes back held once for the caller (as `retain`), and
    /// held before anything is decoded: what nobody holds is the first to go when the
    /// cache is over its budget.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn load_embedded(&mut self, key: &str, bytes: &'static [u8], rgba: Option<(i32, i32)>, mw: i32, mh: i32, frames: bool, asynchronous: bool) -> PictureId {
        let ekey = cache_key(key, mw, mh, frames);
        let found = self.find(&ekey);
        // The same name looked for while running first (a source worked out by a binding)
        // and found nowhere: its error must not stand for the picture the binary ships, or
        // every Image of it shows nothing from then on. The picture goes into that entry,
        // so what bound to it has it too.
        let failed_lookup = found.and_then(|t| self.arena.get(t.0)).is_some_and(|p| p.status == ImageStatus::Error && !p.job_source.is_empty());
        let t = match found {
            Some(t) if !failed_lookup => {
                self.retain(t);
                return t;
            }
            Some(t) => {
                if let Some(p) = self.arena.get_mut(t.0) {
                    p.job_source.clear(); // shipped with the app now
                    p.evictable = false;
                    p.status = ImageStatus::Null;
                }
                self.bump_revision(); // they were laid out with no picture
                t
            }
            None => self.add(&ekey, false), // shipped with the app: never dropped
        };
        self.retain(t);
        if let Some((w, h)) = rgba {
            // Pixels, already decoded at build time. Borrowed when they are wanted whole,
            // and box-filtered into their own copy when not.
            let mut d = Decoded { w, h, ..Decoded::default() };
            if mw > 0 || mh > 0 {
                d.rgba = bytes.to_vec();
                shrink_to(&mut d, mw, mh);
            }
            if d.rgba.is_empty() || (d.w == w && d.h == h) {
                if let Some(p) = self.arena.get_mut(t.0) {
                    p.borrowed = Some(bytes);
                    (p.width, p.height, p.status) = (w, h, ImageStatus::Ready);
                }
            } else {
                self.take(t, d);
            }
            return t;
        }
        // the bytes are in the binary and last for the process, so a worker can decode
        // them exactly as it decodes a file's
        if asynchronous {
            if let Some(p) = self.arena.get_mut(t.0) {
                p.status = ImageStatus::Loading;
                (p.job_bytes, p.job_mw, p.job_mh, p.job_frames) = (Some(bytes), mw, mh, frames);
            }
            self.enqueue_decode(t);
            return t;
        }
        let mut d = Decoded::default();
        if decode_any(bytes, &mut d, mw, mh, frames) {
            if d.anim.is_some() {
                d.anim_bytes = Some(Bytes::Static(bytes));
            }
            self.take(t, d);
        } else {
            self.fail(t, key, &d.error);
        }
        t
    }

    /// What a path, a URL or a provider's name comes to: found in the cache, or read and
    /// decoded now, or queued for a worker. Held once for the caller.
    pub(crate) fn load_source(&mut self, ask: &LoadAsk) -> PictureId {
        // the size asked for is part of what a picture is: the same file wanted at two
        // sizes is two pictures, not one shared at the larger
        let key = cache_key(ask.source, ask.mw, ask.mh, ask.frames);
        if let Some(t) = self.find(&key) {
            self.retain(t);
            return t;
        }
        // Bytes handed in are this thread's, so decoded here rather than on a worker. With
        // no source to decode again from, the pixels are kept beside the texture.
        if let Some(bytes) = self.put.iter().find(|p| p.0 == ask.source).map(|p| p.1.clone()) {
            let t = self.add(&key, true);
            self.retain(t);
            let mut d = Decoded::default();
            if decode_any(&bytes, &mut d, ask.mw, ask.mh, false) {
                self.take(t, d);
            } else {
                self.fail(t, ask.source, &d.error);
            }
            return t;
        }
        // a path that is not the app's own, or a provider's, is found while running and can
        // be let go of and found again
        let t = self.add(&key, is_runtime_source(ask.source));
        self.retain(t);
        if let Some(p) = self.arena.get_mut(t.0) {
            p.status = ImageStatus::Loading;
            // what it was read from and how, kept for decoding it again
            p.job_source = ask.source.to_string();
            (p.job_mw, p.job_mh, p.job_frames) = (ask.mw, ask.mh, ask.frames);
        }
        // a picture on the web is always fetched and decoded on a worker: the frame thread
        // does not wait on a server
        if !ask.asynchronous && !is_web_url(ask.source) {
            let mut d = Decoded::default();
            load_now(ask.source, ask.mw, ask.mh, ask.frames, &mut d);
            if d.error.is_empty() && d.w > 0 {
                self.take(t, d);
            } else {
                let why = if d.error.is_empty() { "nothing came of it".to_string() } else { d.error };
                self.fail(t, ask.source, &why);
            }
            return t;
        }
        self.enqueue_decode(t);
        t
    }

    /// Takes a decode the worker has finished. True when the picture landed, so whoever
    /// holds it is laid out again; `wants_frame` when it is still decoding and the host
    /// cannot be woken.
    pub(crate) fn collect(&mut self, t: PictureId, wants_frame: &mut bool) {
        let Some(p) = self.arena.get_mut(t.0) else { return };
        if p.taken {
            return;
        }
        if !p.done() {
            // Decoding on a worker: looked at again in the next frame, which the worker
            // wakes the host for when it is done -- or, for a host that cannot be woken,
            // the one straight after this.
            if p.status == ImageStatus::Loading && !host_wakes() {
                *wants_frame = true;
            }
            return;
        }
        let out = p.job.as_ref().map(|j| std::mem::take(&mut *lock(&j.out))).unwrap_or_default();
        if out.skipped {
            // let go of while it waited in the queue, and taken up again since: decoded
            // after all
            self.enqueue_decode(t);
            return;
        }
        p.taken = true;
        // Either way the item's natural size has just changed from the nothing it was
        // while the worker ran, and what was laid out around it is stale -- unless this was
        // the picture decoded again, at the size it already had.
        let reloading = std::mem::replace(&mut p.reloading, false);
        let key = p.key.clone();
        if !reloading {
            self.bump_revision();
        }
        match out.decoded {
            Some(d) if d.error.is_empty() && d.w > 0 => self.take(t, d),
            Some(d) => self.fail(t, &key, if d.error.is_empty() { "nothing came of it" } else { &d.error }),
            None => self.fail(t, &key, "nothing came of it"),
        }
    }

    // ---- textures ----

    fn upload(&mut self, t: PictureId) {
        let Some(p) = self.arena.get_mut(t.0) else { return };
        if p.status == ImageStatus::Error || p.width <= 0 || p.height <= 0 {
            return;
        }
        let px: &[u8] = match p.borrowed {
            Some(b) => b,
            None => &p.owned,
        };
        let n = p.width as usize * p.height as usize * 4;
        if px.len() < n {
            return;
        }
        let _t = rdil_core::trace::scope("upload picture");
        // Premultiplied, as a texture holds them: into a buffer kept for the next. An
        // opaque picture (a photo, every JPEG) is the same premultiplied, and goes as it
        // is: the copy was half of a grid thumbnail's upload on a phone's small cores.
        // (The old name belonged to a context that is gone, so there is nothing to free.)
        p.id = if all_opaque(&px[..n]) {
            gpu::create_texture(p.width, p.height, gpu::Format::Rgba8, Some(&px[..n]))
        } else {
            self.premul.resize(n, 0);
            premultiply_rgba(&px[..n], &mut self.premul);
            gpu::create_texture(p.width, p.height, gpu::Format::Rgba8, Some(&self.premul))
        };
        p.generation = gpu::generation();
        // After a still's upload a buffer a large picture grew is given back. Kept, it
        // stayed the size of the largest translucent picture ever uploaded for the life of
        // the process -- 48 MB after one 4000 x 3000 PNG (review 2026-12-11 M1). Thumbnails
        // keep theirs; an animation's frames (upload_player) never give it back.
        if self.premul.capacity() > (4 << 20) {
            self.premul = Vec::new();
        }
        // A still read while running is a texture now, and can be read again: its pixels
        // go, instead of staying beside the texture for as long as it is cached.
        // Animations keep theirs, as do pictures in the binary.
        if p.id != 0 && p.evictable && p.borrowed.is_none() && !p.job_source.is_empty() && p.anim.is_none() && !p.owned.is_empty() {
            p.owned = Vec::new();
            p.cpu_dropped = true;
        }
    }

    /// The texture `t` is drawn with, uploaded now if the context does not have it, or 0
    /// while it is being decoded again -- or while it waits its turn to upload.
    pub(crate) fn texture_of(&mut self, t: PictureId, frame_serial: u64) -> TextureId {
        let Some(p) = self.arena.get_mut(t.0) else { return 0 };
        if p.id == 0 || p.generation != gpu::generation() {
            if p.cpu_dropped {
                // its decode again, the pixels having gone once it was a texture
                p.cpu_dropped = false;
                p.reloading = true;
                p.status = ImageStatus::Loading;
                p.taken = false;
                p.id = 0;
                self.enqueue_decode(t);
                return 0;
            }
            if frame_serial != self.upload_frame {
                self.upload_frame = frame_serial;
                self.upload_bytes = 0;
            }
            let bytes = p.width.max(0) as usize * p.height.max(0) as usize * 4;
            // (a host that counts no frames -- the serial stays 0 -- is not paced)
            if p.paced && frame_serial != 0 && self.upload_bytes > 0 && self.upload_bytes + bytes > UPLOAD_BUDGET {
                p.upload_wait = true;
                wake_host(); // a next frame, to take it
                return 0;
            }
            self.upload(t);
            self.upload_bytes += bytes;
            let Some(p) = self.arena.get_mut(t.0) else { return 0 };
            p.upload_wait = false;
            return p.id;
        }
        p.id
    }
}

/// Pictures found while running are kept only while they are shown and, after that, while
/// their decoded pixels add up to no more than a budget, least recently shown first out.
/// 64 MB by default. Call from the frame thread.
pub fn set_image_cache_budget(bytes: usize) {
    with(|p| {
        p.budget = bytes;
        p.trim();
    });
}

pub fn image_cache_budget() -> usize {
    with(|p| p.budget)
}

/// Pixels of the pictures that can be dropped.
pub fn image_cache_bytes() -> usize {
    with(|p| p.used)
}

/// Every picture the cache holds, of every kind.
pub fn image_cache_pictures() -> usize {
    with(|p| p.arena.len())
}

/// The system asks for memory back (a host's low-memory call): every picture nobody shows
/// goes, whatever the budget says.
pub fn release_unused_images() {
    with(|p| p.release_unused());
}

// ---------------------------------------------------------------------------
// A picture held outside any Image
// ---------------------------------------------------------------------------

/// A picture shown by something that is not an Image element (a DocumentPage's book
/// pictures, DIL's DocPictureSet): the same cache, decoder and budget, decoded on a worker
/// to `max_w` wide, held while this lives and let go when it drops. Frame thread only.
pub struct HeldPicture {
    t: PictureId,
}

impl HeldPicture {
    pub fn load(source: &str, max_w: i32) -> HeldPicture {
        with(|p| HeldPicture { t: p.load_source(&LoadAsk { source, mw: max_w, mh: 0, frames: false, asynchronous: true }) })
    }

    /// What it is doing, a decode that finished taken first.
    pub fn status(&self) -> ImageStatus {
        let mut wants_frame = false;
        let st = with(|p| {
            p.collect(self.t, &mut wants_frame);
            p.get(self.t).map_or(ImageStatus::Error, |x| x.status)
        });
        if wants_frame {
            wake_host();
        }
        st
    }

    /// Draws it into the rectangle, if it has a texture yet; true if it drew.
    pub fn paint(&self, dl: &mut rdil_render::draw::DrawList, a: rdil_render::draw::Vec2, b: rdil_render::draw::Vec2) -> bool {
        let tex = with(|p| p.texture_of(self.t, 0));
        if tex == 0 {
            return false;
        }
        dl.add_image(tex, a, b, rdil_render::draw::Vec2::new(0.0, 0.0), rdil_render::draw::Vec2::new(1.0, 1.0), 0xFFFF_FFFF);
        true
    }

    /// Moves when what paint() draws would: for a paint signature.
    pub fn paint_sig(&self) -> u64 {
        with(|p| p.get(self.t).map_or(0, |x| (x.status as u64) << 40 ^ (x.id as u64) << 8 ^ self.t.bits()))
    }
}

impl Drop for HeldPicture {
    fn drop(&mut self) {
        with(|p| p.release(self.t));
    }
}
