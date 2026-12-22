//! rdil-media: the device's photo and video library: what a gallery app lists, shows,
//! trashes and moves (DIL's dil/media; the app's MEDIA_LIBRARY, the facade's
//! `media_library` feature).
//!
//! An album is a folder that holds media ("DCIM/Camera/", relative to the volume, with a
//! trailing slash), so moving a picture to another album is moving its file.
//!
//! - Desktop (Windows, Linux, macOS): the same calls over a folder of pictures --
//!   set_desktop_root(), or $DIL_MEDIA_ROOT, or the user's Pictures folder -- each
//!   subfolder holding pictures an album, trash a hidden ".dil-trash" folder beside them.
//!   There so a gallery runs and is tested on the desktop, not to be a photo manager.
//! - Android: MediaStore, through DIL's DilMedia.java (src/android.rs, its dex embedded).
//!
//! Pictures for an Image: register_image_providers() installs "image://dilthumb/<key>"
//! and "image://dilmedia/<key>" (`key` is Item::key(), anything after a further "/"
//! ignored). Every call is a blocking query or update; any thread.

#![cfg_attr(target_os = "android", allow(dead_code))]

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::{access, albums, decode, folder_path, generation, ids, item, items, move_to, open_external, remove, request_access, scan, share, thumbnail, trash, uri, version, watch_uris};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Image,
    Video,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// MediaStore's _ID (desktop: a hash of the path)
    pub id: i64,
    pub kind: Kind,
    /// the file's name
    pub name: String,
    /// relative to the volume, with a trailing "/"; "/" for the top level
    pub folder: String,
    /// absolute, for reading the bytes
    pub path: String,
    pub mime: String,
    pub size: i64,
    /// when it was taken, else when it was last modified
    pub taken_ms: i64,
    /// the file's modification time, to the second
    pub modified_ms: i64,
    /// as stored, before `orientation`
    pub width: i32,
    pub height: i32,
    /// degrees clockwise the picture is shown turned
    pub orientation: i32,
    pub duration_ms: i64,
    /// grows as the item changes (desktop: the library's walk numbering)
    pub generation: i64,
    pub trashed: bool,
    /// a trashed item's: when it is deleted for good
    pub expires_ms: i64,
}

impl Item {
    /// What the image providers take: "i<id>" or "v<id>".
    pub fn key(&self) -> String {
        format!("{}{}", if self.kind == Kind::Video { "v" } else { "i" }, self.id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Album {
    /// the key: "DCIM/Camera/"
    pub folder: String,
    /// the folder's last part
    pub name: String,
    /// photos and videos in it, not trashed
    pub count: i32,
    pub videos: i32,
    pub cover_id: i64,
    pub cover_kind: Kind,
    pub cover_modified_ms: i64,
    /// when the newest one was taken
    pub latest_ms: i64,
    pub bytes: i64,
}

impl Album {
    pub fn cover_key(&self) -> String {
        format!("{}{}", if self.cover_kind == Kind::Video { "v" } else { "i" }, self.cover_id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    None,
    Read,
    All,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    /// "" every folder; "/" the top level
    pub folder: String,
    pub trashed: bool,
    pub images: bool,
    pub videos: bool,
    /// only what changed after this
    pub since_generation: i64,
    /// 0 = all
    pub limit: i32,
    pub offset: i32,
    pub oldest_first: bool,
}

impl Default for Query {
    fn default() -> Query {
        Query { folder: String::new(), trashed: false, images: true, videos: true, since_generation: 0, limit: 0, offset: 0, oldest_first: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemId {
    pub kind: Kind,
    pub id: i64,
}

const TRASH: &str = ".dil-trash";
/// a trashed item stays this long
const TRASH_KEEP_MS: i64 = 30 * 24 * 3600 * 1000;
const WALK_KEEP: Duration = Duration::from_millis(1500);

#[derive(Default)]
struct Walk {
    valid: bool,
    root: String,
    at: Option<Instant>,
    items: Vec<Item>,
}

#[derive(Default)]
struct State {
    root: String,
    generation: i64,
    /// (trashed, id) -> (fingerprint, generation)
    seen: HashMap<(bool, i64), (u64, i64)>,
    index: HashMap<(bool, Kind, i64), Item>,
    walk: [Walk; 2],
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

fn kind_of(name: &str) -> Option<(Kind, &'static str)> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "jpg" | "jpeg" => (Kind::Image, "image/jpeg"),
        "png" => (Kind::Image, "image/png"),
        "gif" => (Kind::Image, "image/gif"),
        "webp" => (Kind::Image, "image/webp"),
        "heic" => (Kind::Image, "image/heic"),
        "heif" => (Kind::Image, "image/heif"),
        "avif" => (Kind::Image, "image/avif"),
        "dng" => (Kind::Image, "image/x-adobe-dng"),
        "mp4" => (Kind::Video, "video/mp4"),
        "mov" => (Kind::Video, "video/quicktime"),
        "mkv" => (Kind::Video, "video/x-matroska"),
        "webm" => (Kind::Video, "video/webm"),
        "3gp" => (Kind::Video, "video/3gpp"),
        "avi" => (Kind::Video, "video/x-msvideo"),
        _ => return None,
    })
}

/// The folder the desktop library is read from.
pub fn desktop_root() -> String {
    let set = st(|s| s.root.clone());
    let mut r = if !set.is_empty() {
        set
    } else {
        match std::env::var("DIL_MEDIA_ROOT") {
            Ok(v) if !v.is_empty() => v,
            _ => {
                let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
                if home.is_empty() { String::new() } else { format!("{home}/Pictures") }
            }
        }
    };
    r = r.replace('\\', "/");
    while r.len() > 1 && r.ends_with('/') {
        r.pop();
    }
    r
}

pub fn set_desktop_root(path: &str) {
    st(|s| {
        s.root = path.to_string();
        // the old root's pictures
        s.index.clear();
        s.walk[0].valid = false;
        s.walk[1].valid = false;
    });
}

/// FNV-1a of the path relative to the root: a desktop item's id.
fn id_of(rel: &str) -> i64 {
    let mut h: u64 = 1_469_598_103_934_665_603;
    for &c in rel.as_bytes() {
        h ^= u64::from(c);
        h = h.wrapping_mul(1_099_511_628_211);
    }
    h &= 0x3fff_ffff_ffff_ffff;
    if h == 0 { 1 } else { h as i64 }
}

fn stat_file(p: &Path) -> Option<(i64, i64)> {
    let m = std::fs::metadata(p).ok()?;
    let mtime = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) * 1000;
    Some((m.len() as i64, mtime))
}

fn scan_dir(base: &Path, trashed: bool, out: &mut Vec<Item>) {
    fn walk(dir: &Path, base: &Path, trashed: bool, out: &mut Vec<Item>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let p = e.path();
            let Ok(t) = e.file_type() else { continue };
            if name.starts_with('.') {
                continue;
            }
            if t.is_dir() {
                walk(&p, base, trashed, out);
                continue;
            }
            if !t.is_file() {
                continue;
            }
            let Some((kind, mime)) = kind_of(&name) else { continue };
            let rel_dir = p.parent().and_then(|d| d.strip_prefix(base).ok()).map(|d| d.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            let folder = if rel_dir.is_empty() { "/".to_string() } else { format!("{rel_dir}/") };
            let Some((size, mtime)) = stat_file(&p) else { continue };
            let id = id_of(&if folder == "/" { name.clone() } else { format!("{folder}{name}") });
            out.push(Item { id, kind, name, folder, path: p.to_string_lossy().replace('\\', "/"), mime: mime.into(), size, taken_ms: mtime, modified_ms: mtime, trashed, ..Default::default() });
        }
    }
    if base.is_dir() {
        walk(base, base, trashed, out);
    }
}

/// Generations: an item's moves on when its size, time or path changes.
fn stamp(v: &mut [Item], trashed: bool) {
    st(|s| {
        let next = s.generation + 1;
        let mut changed = false;
        let mut here = HashSet::new();
        for it in v.iter_mut() {
            let mut h: u64 = 1_469_598_103_934_665_603;
            let path_hash = {
                use std::hash::{Hash, Hasher};
                let mut d = std::collections::hash_map::DefaultHasher::new();
                it.path.hash(&mut d);
                d.finish()
            };
            for part in [it.size as u64, it.modified_ms as u64, path_hash] {
                h ^= part;
                h = h.wrapping_mul(1_099_511_628_211);
            }
            let seen = s.seen.entry((trashed, it.id)).or_insert((0, 0));
            if seen.1 == 0 || seen.0 != h {
                *seen = (h, next);
                changed = true;
            }
            it.generation = seen.1;
            here.insert(it.id);
        }
        let before = s.seen.len();
        s.seen.retain(|k, _| k.0 != trashed || here.contains(&k.1));
        if s.seen.len() != before {
            changed = true;
        }
        if changed {
            s.generation = next;
        }
        s.index.retain(|k, _| k.0 != trashed);
        for it in v.iter() {
            s.index.insert((trashed, it.kind, it.id), it.clone());
        }
    });
}

fn trash_times_file(root: &str) -> String {
    format!("{root}/{TRASH}/.trashed")
}

fn read_trash_times(root: &str) -> BTreeMap<String, i64> {
    std::fs::read_to_string(trash_times_file(root)).unwrap_or_default().lines().filter_map(|l| l.rsplit_once('\t').map(|(k, v)| (k.to_string(), v.parse().unwrap_or(0)))).collect()
}

fn write_trash_times(root: &str, times: &BTreeMap<String, i64>) {
    let text: String = times.iter().map(|(k, v)| format!("{k}\t{v}\n")).collect();
    let _ = std::fs::write(trash_times_file(root), text);
}

fn walk_items(trashed: bool) -> Vec<Item> {
    let mut v = Vec::new();
    let r = desktop_root();
    if r.is_empty() {
        return v;
    }
    scan_dir(&PathBuf::from(if trashed { format!("{r}/{TRASH}") } else { r.clone() }), trashed, &mut v);
    if trashed && !v.is_empty() {
        let times = read_trash_times(&r);
        for it in &mut v {
            let k = if it.folder == "/" { it.name.clone() } else { format!("{}{}", it.folder, it.name) };
            it.expires_ms = times.get(&k).copied().unwrap_or(it.modified_ms) + TRASH_KEEP_MS;
        }
    }
    stamp(&mut v, trashed);
    v
}

/// A walk of the library, kept for 1.5 s (a gallery asks albums() and items() together).
fn all_items(trashed: bool, fresh: bool) -> Vec<Item> {
    let i = usize::from(trashed);
    if !fresh {
        let r = desktop_root();
        if let Some(v) = st(|s| {
            let w = &s.walk[i];
            (w.valid && w.root == r && w.at.is_some_and(|a| a.elapsed() < WALK_KEEP)).then(|| w.items.clone())
        }) {
            return v;
        }
    }
    let v = walk_items(trashed);
    let r = desktop_root();
    st(|s| s.walk[i] = Walk { valid: true, root: r, at: Some(Instant::now()), items: v.clone() });
    v
}

fn forget_walks() {
    st(|s| {
        s.walk[0].valid = false;
        s.walk[1].valid = false;
    });
}

fn newer(a: &Item, b: &Item) -> std::cmp::Ordering {
    b.taken_ms.cmp(&a.taken_ms).then(b.id.cmp(&a.id))
}

/// What the app may do now: on a desktop All whenever the root folder exists.
#[cfg(not(target_os = "android"))]
pub fn access() -> Access {
    let r = desktop_root();
    if cfg!(any(target_os = "android", target_os = "ios")) || r.is_empty() || !Path::new(&r).is_dir() { Access::None } else { Access::All }
}

/// Opens the system's page that grants access (Android); false on a desktop.
#[cfg(not(target_os = "android"))]
pub fn request_access() -> bool {
    false
}

fn no_folder() -> String {
    format!("no picture folder at {}", desktop_root())
}

/// Every folder that holds a photo or a video, the newest first.
#[cfg(not(target_os = "android"))]
pub fn albums() -> Result<Vec<Album>, String> {
    if access() == Access::None {
        return Err(no_folder());
    }
    let mut items = all_items(false, false);
    items.sort_by(newer);
    let mut out: Vec<Album> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for it in &items {
        let i = *at.entry(it.folder.clone()).or_insert_with(|| {
            let trimmed = if it.folder.len() <= 1 { "" } else { &it.folder[..it.folder.len() - 1] };
            let name = if trimmed.is_empty() { "Internal storage".to_string() } else { trimmed.rsplit('/').next().unwrap_or(trimmed).to_string() };
            out.push(Album { folder: it.folder.clone(), name, cover_id: it.id, cover_kind: it.kind, cover_modified_ms: it.modified_ms, latest_ms: it.taken_ms, ..Default::default() });
            out.len() - 1
        });
        let a = &mut out[i];
        a.count += 1;
        a.videos += i32::from(it.kind == Kind::Video);
        a.bytes += it.size;
    }
    Ok(out)
}

/// Newest first (by taken_ms) unless the query says otherwise.
#[cfg(not(target_os = "android"))]
pub fn items(q: &Query) -> Result<Vec<Item>, String> {
    if access() == Access::None {
        return Err(no_folder());
    }
    let mut out: Vec<Item> = all_items(q.trashed, false)
        .into_iter()
        .filter(|it| (q.folder.is_empty() || it.folder == q.folder) && !(it.kind == Kind::Image && !q.images) && !(it.kind == Kind::Video && !q.videos) && !(q.since_generation > 0 && it.generation <= q.since_generation))
        .collect();
    out.sort_by(newer);
    if q.oldest_first {
        out.reverse();
    }
    if q.offset > 0 {
        out.drain(..(q.offset as usize).min(out.len()));
    }
    if q.limit > 0 {
        out.truncate(q.limit as usize);
    }
    Ok(out)
}

/// Every photo and video not trashed, as kind and id only.
#[cfg(not(target_os = "android"))]
pub fn ids() -> Result<Vec<ItemId>, String> {
    if access() == Access::None {
        return Err(no_folder());
    }
    Ok(all_items(false, false).iter().map(|it| ItemId { kind: it.kind, id: it.id }).collect())
}

/// One item, by kind and id: looked up where it was, else in a fresh walk.
#[cfg(not(target_os = "android"))]
pub fn item(kind: Kind, id: i64) -> Option<Item> {
    for trashed in [false, true] {
        let hit = st(|s| s.index.get(&(trashed, kind, id)).cloned());
        let Some(hit) = hit else { continue };
        if stat_file(Path::new(&hit.path)) == Some((hit.size, hit.modified_ms)) {
            return Some(hit);
        }
        // moved or changed since: look again
        break;
    }
    [false, true].into_iter().find_map(|t| all_items(t, true).into_iter().find(|it| it.id == id && it.kind == kind))
}

/// Grows every time anything in the library is added, changed or removed.
#[cfg(not(target_os = "android"))]
pub fn generation() -> i64 {
    all_items(false, true);
    all_items(true, true);
    st(|s| s.generation)
}

/// Changes when the library was rebuilt and generations started over.
#[cfg(not(target_os = "android"))]
pub fn version() -> String {
    format!("desktop:{}", desktop_root())
}

/// Where a folder of the library is on disk, with a trailing "/".
#[cfg(not(target_os = "android"))]
pub fn folder_path(folder: &str) -> String {
    let mut r = desktop_root();
    if r.is_empty() {
        return r;
    }
    if !r.ends_with('/') {
        r.push('/');
    }
    if folder.is_empty() || folder == "/" {
        return r;
    }
    if folder.ends_with('/') { format!("{r}{folder}") } else { format!("{r}{folder}/") }
}

/// Files the app wrote into the library, made known to it (a desktop: nothing to do).
#[cfg(not(target_os = "android"))]
pub fn scan(_paths: &[String]) -> Result<(), String> {
    Ok(())
}

/// The file:// URL on a desktop.
#[cfg(not(target_os = "android"))]
pub fn uri(kind: Kind, id: i64) -> String {
    item(kind, id).map_or_else(String::new, |it| if it.path.starts_with('/') { format!("file://{}", it.path) } else { format!("file:///{}", it.path) })
}

/// The shell's default app for it.
#[cfg(not(target_os = "android"))]
pub fn open_external(cx: &mut rdil_ui::Cx, kind: Kind, id: i64) -> bool {
    let u = uri(kind, id);
    !u.is_empty() && rdil_ui::screen::url::open_external(cx, &u)
}

/// The system's share sheet: false on a desktop.
#[cfg(not(target_os = "android"))]
pub fn share(_items: &[Item], _title: &str) -> bool {
    false
}

/// Box-filtered down to fit `max_w` x `max_h` (alpha-weighted, as DIL's fit()).
fn fit(rgba: Vec<u8>, w: i32, h: i32, max_w: i32, max_h: i32) -> (Vec<u8>, i32, i32) {
    let mut s = 1.0f64;
    if max_w > 0 && w > max_w {
        s = s.min(f64::from(max_w) / f64::from(w));
    }
    if max_h > 0 && h > max_h {
        s = s.min(f64::from(max_h) / f64::from(h));
    }
    if s >= 1.0 {
        return (rgba, w, h);
    }
    let nw = ((f64::from(w) * s + 0.5) as i32).max(1);
    let nh = ((f64::from(h) * s + 0.5) as i32).max(1);
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let y0 = (i64::from(y) * i64::from(h) / i64::from(nh)) as i32;
        let y1 = ((i64::from(y + 1) * i64::from(h) / i64::from(nh)) as i32).max(y0 + 1);
        for x in 0..nw {
            let x0 = (i64::from(x) * i64::from(w) / i64::from(nw)) as i32;
            let x1 = ((i64::from(x + 1) * i64::from(w) / i64::from(nw)) as i32).max(x0 + 1);
            let (mut acc, mut alpha) = ([0u64; 3], 0u64);
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let p = &rgba[((yy * w + xx) * 4) as usize..];
                    for k in 0..3 {
                        acc[k] += u64::from(p[k]) * u64::from(p[3]);
                    }
                    alpha += u64::from(p[3]);
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u64;
            let o = &mut out[((y * nw + x) * 4) as usize..];
            for k in 0..3 {
                o[k] = (acc[k] + alpha / 2).checked_div(alpha).map_or(0, |v| v as u8);
            }
            o[3] = ((alpha + n / 2) / n) as u8;
        }
    }
    (out, nw, nh)
}

fn picture(kind: Kind, id: i64, max_w: i32, max_h: i32) -> Result<(Vec<u8>, i32, i32), String> {
    let it = item(kind, id).ok_or("no such item")?;
    if kind == Kind::Video {
        return Err("no video frames on a desktop".into());
    }
    let bytes = std::fs::read(&it.path).map_err(|_| format!("cannot read {}", it.path))?;
    let (rgba, w, h) = rdil_ui::pictures::decode_image_bytes(&bytes, max_w, max_h).map_err(|e| if e.is_empty() { format!("cannot decode {}", it.path) } else { e })?;
    Ok(fit(rgba, w, h, max_w, max_h))
}

/// The system's thumbnail, about `w` x `h`, straight RGBA (a desktop decodes the file).
#[cfg(not(target_os = "android"))]
pub fn thumbnail(kind: Kind, id: i64, w: i32, h: i32) -> Result<(Vec<u8>, i32, i32), String> {
    picture(kind, id, w, h)
}

/// The picture itself, no larger than `max_w` x `max_h` (0: unbounded), straight RGBA.
#[cfg(not(target_os = "android"))]
pub fn decode(kind: Kind, id: i64, max_w: i32, max_h: i32) -> Result<(Vec<u8>, i32, i32), String> {
    picture(kind, id, max_w, max_h)
}

fn parse_key(key: &str) -> Option<(Kind, i64)> {
    let kind = match key.as_bytes().first()? {
        b'i' => Kind::Image,
        b'v' => Kind::Video,
        _ => return None,
    };
    let digits: String = key[1..].chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
    let rest = &key[1 + digits.len()..];
    if digits.is_empty() || !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    let id: i64 = digits.parse().ok()?;
    (id != 0).then_some((kind, id))
}

const THUMB_DEFAULT: i32 = 320;

fn thumb_provider(key: &str, want_w: i32, want_h: i32) -> Option<(Vec<u8>, i32, i32)> {
    let (kind, id) = parse_key(key)?;
    let (w, h) = match (want_w > 0, want_h > 0) {
        (false, false) => (THUMB_DEFAULT, THUMB_DEFAULT),
        (false, true) => (want_h, want_h),
        (true, false) => (want_w, want_w),
        _ => (want_w, want_h),
    };
    thumbnail(kind, id, w, h).ok()
}

fn full_provider(key: &str, want_w: i32, want_h: i32) -> Option<(Vec<u8>, i32, i32)> {
    let (kind, id) = parse_key(key)?;
    decode(kind, id, want_w, want_h).ok()
}

/// "dilthumb" and "dilmedia", for Image sources. Once.
pub fn register_image_providers() {
    rdil_ui::pictures::add_image_sized_provider("dilthumb", thumb_provider);
    rdil_ui::pictures::add_image_sized_provider("dilmedia", full_provider);
}

/// A name free in `dir`: "x.jpg", else "x (1).jpg", ...
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    (1..10000).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists()).unwrap_or(p)
}

fn move_file(from: &Path, dir: &Path, name: &str) -> Result<PathBuf, String> {
    let _ = std::fs::create_dir_all(dir);
    let to = free_name(dir, name);
    std::fs::rename(from, &to).map_err(|e| e.to_string())?;
    Ok(to)
}

/// Into the trash or back out of it; how many changed, and why the first that failed did.
#[cfg(not(target_os = "android"))]
pub fn trash(list: &[Item], trashed: bool) -> (i32, String) {
    let r = desktop_root();
    let (mut n, mut err) = (0, String::new());
    let mut times = read_trash_times(&r);
    let base = PathBuf::from(format!("{r}/{TRASH}"));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) * 1000;
    let mut wrote = false;
    for it in list.iter().filter(|it| it.trashed != trashed) {
        let dir = if trashed { PathBuf::from(format!("{r}/{TRASH}/{}", it.folder)) } else { PathBuf::from(format!("{r}/{}", it.folder)) };
        match move_file(Path::new(&it.path), &dir, &it.name) {
            Err(e) => {
                if err.is_empty() {
                    err = e;
                }
            }
            Ok(landed) => {
                n += 1;
                wrote = true;
                if trashed {
                    // its place under the trash, as the walk looks it up
                    if let Ok(rel) = landed.strip_prefix(&base) {
                        times.insert(rel.to_string_lossy().replace('\\', "/"), now);
                    }
                } else {
                    times.remove(&if it.folder == "/" { it.name.clone() } else { format!("{}{}", it.folder, it.name) });
                }
            }
        }
    }
    if wrote {
        write_trash_times(&r, &times);
    }
    forget_walks();
    (n, err)
}

/// Deleted for good, now.
#[cfg(not(target_os = "android"))]
pub fn remove(list: &[Item]) -> (i32, String) {
    let (mut n, mut err) = (0, String::new());
    for it in list {
        match std::fs::remove_file(&it.path) {
            Ok(()) => n += 1,
            Err(e) => {
                if err.is_empty() {
                    err = e.to_string();
                }
            }
        }
    }
    forget_walks();
    (n, err)
}

fn clean_folder(f: &str) -> String {
    let mut f = f.replace('\\', "/").trim_start_matches('/').to_string();
    if !f.is_empty() && !f.ends_with('/') {
        f.push('/');
    }
    f
}

fn safe_folder(f: &str) -> bool {
    !f.contains(':') && f.split('/').all(|p| p != ".." && p != "." && !p.starts_with('.'))
}

/// Into another folder (made if it is not there), keeping their names (" (1)" added when
/// taken).
#[cfg(not(target_os = "android"))]
pub fn move_to(list: &[Item], folder: &str) -> (i32, String) {
    let f = clean_folder(folder);
    if f.is_empty() || !safe_folder(&f) {
        return (0, format!("not a folder an album can be: {folder}"));
    }
    let r = desktop_root();
    let (mut n, mut err) = (0, String::new());
    for it in list.iter().filter(|it| it.folder != f && !it.trashed) {
        match move_file(Path::new(&it.path), &PathBuf::from(format!("{r}/{f}")), &it.name) {
            Ok(_) => n += 1,
            Err(e) => {
                if err.is_empty() {
                    err = e;
                }
            }
        }
    }
    forget_walks();
    (n, err)
}

/// The folder a new album goes in: "Pictures/<name>/", the name cleaned; "" for a name
/// with nothing usable in it.
pub fn album_folder_for(name: &str) -> String {
    let mut clean: String = name.chars().filter(|&c| c >= ' ' && !"/\\:*?\"<>|".contains(c)).collect();
    clean = clean.trim_start_matches(' ').to_string();
    if clean.len() > 120 {
        let mut cut = 120;
        while !clean.is_char_boundary(cut) {
            cut -= 1;
        }
        clean.truncate(cut);
    }
    let clean = clean.trim_end_matches([' ', '.']);
    if clean.is_empty() { String::new() } else { format!("Pictures/{clean}/") }
}

/// The content URIs a work request watches for new media (Android); none on a desktop.
#[cfg(not(target_os = "android"))]
pub fn watch_uris() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library of four pictures in two albums, walked, trashed, moved, decoded.
    #[test]
    fn a_desktop_library() {
        let root = std::env::temp_dir().join(format!("rdil-media-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let png = {
            // a 4x2 red PNG, through rdil-image's encoder
            let rgba: Vec<u8> = (0..8).flat_map(|_| [255u8, 0, 0, 255]).collect();
            rdil_image::encode::encode_png(&rgba, 4, 2, 6)
        };
        for (dir, name) in [("DCIM/Camera", "a.png"), ("DCIM/Camera", "b.png"), ("Screenshots", "c.png"), ("", "top.png")] {
            let d = root.join(dir);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(name), &png).unwrap();
        }
        std::fs::write(root.join("DCIM/Camera/notes.txt"), b"not a picture").unwrap();
        set_desktop_root(&root.to_string_lossy());
        assert_eq!(access(), Access::All);
        let a = albums().unwrap();
        assert_eq!(a.len(), 3, "{a:#?}");
        let cam = a.iter().find(|x| x.folder == "DCIM/Camera/").unwrap();
        assert_eq!((cam.name.as_str(), cam.count), ("Camera", 2));
        assert!(a.iter().any(|x| x.folder == "/" && x.name == "Internal storage"));
        let all = items(&Query::default()).unwrap();
        assert_eq!(all.len(), 4);
        let cam_items = items(&Query { folder: "DCIM/Camera/".into(), ..Default::default() }).unwrap();
        assert_eq!(cam_items.len(), 2);
        let g0 = generation();
        // trash one, then put it back
        let (n, e) = trash(&cam_items[..1], true);
        assert_eq!((n, e.as_str()), (1, ""));
        assert_eq!(items(&Query::default()).unwrap().len(), 3);
        let t = items(&Query { trashed: true, ..Default::default() }).unwrap();
        assert_eq!(t.len(), 1);
        assert!(t[0].expires_ms > t[0].modified_ms);
        assert!(generation() > g0);
        assert_eq!(trash(&t, false).0, 1);
        assert_eq!(items(&Query::default()).unwrap().len(), 4);
        // move into a new album; the name kept
        let shot = items(&Query { folder: "Screenshots/".into(), ..Default::default() }).unwrap();
        let dest = album_folder_for("Holidays: 2026?");
        assert_eq!(dest, "Pictures/Holidays 2026/");
        assert_eq!(move_to(&shot, &dest).0, 1);
        assert_eq!(items(&Query { folder: dest.clone(), ..Default::default() }).unwrap()[0].name, "c.png");
        assert_eq!(move_to(&shot, "../out").0, 0, "not a folder an album can be");
        // a picture, by its key, through the provider's path
        let one = &items(&Query::default()).unwrap()[0];
        let (px, w, h) = decode(one.kind, one.id, 0, 0).unwrap();
        assert_eq!((w, h, px.len()), (4, 2, 32));
        assert_eq!(&px[..4], &[255, 0, 0, 255]);
        let (_, tw, th) = thumbnail(one.kind, one.id, 2, 2).unwrap();
        assert_eq!((tw, th), (2, 1));
        assert_eq!(parse_key(&format!("{}/123456", one.key())), Some((one.kind, one.id)));
        assert_eq!(parse_key("x12"), None);
        assert!(uri(one.kind, one.id).starts_with("file://"));
        assert_eq!(remove(std::slice::from_ref(one)).0, 1);
        assert_eq!(items(&Query::default()).unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&root);
    }
}
