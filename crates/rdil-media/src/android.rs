//! Android: MediaStore through dil.DilMedia (DIL's dil_media_android.cpp; the Java is
//! DIL's, dexed by build.rs). Lists come back packed (big-endian, DataOutputStream's), a
//! picture as a Bitmap read through getPixels (straight ARGB, so nothing to unpremultiply).

use crate::{Access, Album, Item, ItemId, Kind, Query};
use rdil_sys::android::jni::{Env, Global, Obj, Val, take_thrown};
use std::sync::{Mutex, OnceLock};

static MEDIA_DEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/media.dex"));

const CTX: &str = "(Landroid/content/Context;";

/// Every static the bridge calls, with its signature: all there, or no bridge.
fn methods() -> Vec<(&'static str, String)> {
    vec![
        ("lastError", "()Ljava/lang/String;".into()),
        ("access", format!("{CTX})I")),
        ("requestAccess", format!("{CTX})Z")),
        ("items", format!("{CTX}Ljava/lang/String;IZZJIIZ)[B")),
        ("ids", format!("{CTX})[J")),
        ("folderPath", "(Ljava/lang/String;)Ljava/lang/String;".into()),
        ("scanWait", format!("{CTX}[Ljava/lang/String;)Z")),
        ("item", format!("{CTX}IJ)[B")),
        ("albums", format!("{CTX})[B")),
        ("generation", format!("{CTX})J")),
        ("version", format!("{CTX})Ljava/lang/String;")),
        ("uri", "(IJ)Ljava/lang/String;".into()),
        ("openExternal", format!("{CTX}IJLjava/lang/String;)Z")),
        ("thumbnail", format!("{CTX}IJII)Landroid/graphics/Bitmap;")),
        ("decode", format!("{CTX}IJII)Landroid/graphics/Bitmap;")),
        ("trash", format!("{CTX}[I[JZ)I")),
        ("remove", format!("{CTX}[I[J[Ljava/lang/String;)I")),
        ("move", format!("{CTX}[I[J[Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)I")),
        ("share", format!("{CTX}[I[JLjava/lang/String;)Z")),
    ]
}

fn sig(name: &str) -> std::ffi::CString {
    let s = methods().into_iter().find(|(n, _)| *n == name).map(|(_, s)| s).unwrap_or_default();
    std::ffi::CString::new(s).unwrap_or_default()
}

fn cname(name: &str) -> std::ffi::CString {
    std::ffi::CString::new(name).unwrap_or_default()
}

/// DilMedia, looked up once a process; asked again while there is no Context yet.
fn class(env: &Env) -> Option<Obj> {
    static CLS: OnceLock<Mutex<Option<Option<Global>>>> = OnceLock::new();
    let m = CLS.get_or_init(Default::default);
    let mut c = m.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(g) = &*c {
        return g.as_ref().and_then(|g| env.local(g));
    }
    let a = rdil_sys::android::glue::activity()?;
    if MEDIA_DEX.is_empty() {
        *c = Some(None);
        return None;
    }
    let cls = env.dex_class(&a.object, a.sdk, MEDIA_DEX, "dil.DilMedia", "dil_media.dex");
    let ok = cls.as_ref().is_some_and(|cl| methods().iter().all(|(n, s)| env.has_static(cl, &cname(n), &cname(s))));
    let _ = take_thrown();
    *c = Some(if ok { cls.as_ref().and_then(|cl| env.global(cl)) } else { None });
    if ok { cls } else { None }
}

struct Bridge {
    env: Env,
    cls: Obj,
    ctx: Obj,
}

fn ready() -> Result<Bridge, String> {
    let env = Env::here().ok_or("no app context yet")?;
    let a = rdil_sys::android::glue::activity().ok_or("no app context yet")?;
    let ctx = env.local(&a.object).ok_or("no app context yet")?;
    let cls = class(&env).ok_or("this build has no media library (media_library, and a JDK when it was built)")?;
    Ok(Bridge { env, cls, ctx })
}

impl Bridge {
    /// What went wrong in the call just made, if anything (DIL's after()).
    fn after(&self) -> Option<String> {
        let threw = take_thrown().is_some();
        let e = self.env.s_obj(&self.cls, c"lastError", c"()Ljava/lang/String;", &[]);
        let _ = take_thrown();
        let why = e.map(|e| self.env.text(&e)).unwrap_or_default();
        if !why.is_empty() {
            Some(why)
        } else if threw {
            Some("MediaStore threw".into())
        } else {
            None
        }
    }

    fn obj(&self, name: &str, args: &[Val<'_>]) -> (Option<Obj>, Option<String>) {
        let r = self.env.s_obj(&self.cls, &cname(name), &sig(name), args);
        (r, self.after())
    }

    fn int(&self, name: &str, args: &[Val<'_>]) -> (i32, Option<String>) {
        let r = self.env.s_int(&self.cls, &cname(name), &sig(name), args).unwrap_or(0);
        (r, self.after())
    }

    fn boolean(&self, name: &str, args: &[Val<'_>]) -> bool {
        let r = self.env.s_boolean(&self.cls, &cname(name), &sig(name), args).unwrap_or(false);
        let _ = self.after();
        r
    }

    fn string(&self, name: &str, args: &[Val<'_>]) -> String {
        let (o, _) = self.obj(name, args);
        o.map(|o| self.env.text(&o)).unwrap_or_default()
    }

    /// The batch DilMedia's list calls take: kinds, ids, and paths and names when asked.
    fn batch(&self, items: &[Item], paths: bool, names: bool) -> Option<(Obj, Obj, Option<Obj>, Option<Obj>)> {
        let kinds: Vec<i32> = items.iter().map(|i| i32::from(i.kind == Kind::Video)).collect();
        let ids: Vec<i64> = items.iter().map(|i| i.id).collect();
        let p = if paths { Some(self.env.strings(&items.iter().map(|i| i.path.as_str()).collect::<Vec<_>>())?) } else { None };
        let n = if names { Some(self.env.strings(&items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>())?) } else { None };
        Some((self.env.ints(&kinds)?, self.env.longs(&ids)?, p, n))
    }

    fn bitmap(&self, bmp: Option<Obj>) -> Result<(Vec<u8>, i32, i32), String> {
        let bmp = bmp.ok_or("no picture")?;
        let env = &self.env;
        let w = env.int(&bmp, c"getWidth", c"()I", &[]).unwrap_or(0);
        let h = env.int(&bmp, c"getHeight", c"()I", &[]).unwrap_or(0);
        let out = if w > 0 && h > 0 {
            let px = env.ints(&vec![0i32; (w * h) as usize]).ok_or("no room for the picture")?;
            env.void(&bmp, c"getPixels", c"([IIIIIII)V", &[Val::L(&px), Val::I(0), Val::I(w), Val::I(0), Val::I(0), Val::I(w), Val::I(h)]);
            let argb = env.read_ints(&px);
            if argb.len() == (w * h) as usize {
                Ok((argb.iter().flat_map(|&p| { let p = p as u32; [(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8] }).collect(), w, h))
            } else {
                Err("the bitmap's pixels could not be read".to_string())
            }
        } else {
            Err("a bitmap DIL cannot read".to_string())
        };
        env.void(&bmp, c"recycle", c"()V", &[]);
        let _ = take_thrown();
        out
    }
}

/// Big-endian reads of DilMedia's packed lists.
struct Reader<'a> {
    p: &'a [u8],
    ok: bool,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> &[u8] {
        if self.p.len() < n {
            self.ok = false;
            return &[];
        }
        let (a, b) = self.p.split_at(n);
        self.p = b;
        a
    }
    fn u8(&mut self) -> u8 {
        self.take(1).first().copied().unwrap_or(0)
    }
    fn i32(&mut self) -> i32 {
        self.take(4).try_into().map_or(0, i32::from_be_bytes)
    }
    fn i64(&mut self) -> i64 {
        self.take(8).try_into().map_or(0, i64::from_be_bytes)
    }
    fn str(&mut self) -> String {
        let n = self.i32();
        if n < 0 {
            self.ok = false;
            return String::new();
        }
        String::from_utf8_lossy(self.take(n as usize)).into_owned()
    }
    fn kind(&mut self) -> Kind {
        if self.u8() == 1 { Kind::Video } else { Kind::Image }
    }
}

fn unpack_items(bytes: &[u8]) -> Vec<Item> {
    let mut r = Reader { p: bytes, ok: true };
    let count = r.i32();
    let mut out = Vec::new();
    for _ in 0..count.max(0) {
        if !r.ok {
            break;
        }
        let it = Item {
            id: r.i64(),
            kind: r.kind(),
            size: r.i64(),
            taken_ms: r.i64(),
            modified_ms: r.i64(),
            width: r.i32(),
            height: r.i32(),
            orientation: r.i32(),
            duration_ms: r.i64(),
            generation: r.i64(),
            trashed: r.u8() != 0,
            expires_ms: r.i64(),
            name: r.str(),
            folder: r.str(),
            path: r.str(),
            mime: r.str(),
        };
        if r.ok {
            out.push(it);
        }
    }
    out
}

fn unpack_albums(bytes: &[u8]) -> Vec<Album> {
    let mut r = Reader { p: bytes, ok: true };
    let count = r.i32();
    let mut out = Vec::new();
    for _ in 0..count.max(0) {
        if !r.ok {
            break;
        }
        let a = Album { folder: r.str(), name: r.str(), count: r.i32(), videos: r.i32(), cover_id: r.i64(), cover_kind: r.kind(), cover_modified_ms: r.i64(), latest_ms: r.i64(), bytes: r.i64() };
        if r.ok {
            out.push(a);
        }
    }
    out
}

fn bytes_of(b: &Bridge, o: Option<Obj>) -> Vec<u8> {
    o.map(|o| b.env.read_bytes(&o, usize::MAX)).unwrap_or_default()
}

pub fn access() -> Access {
    let Ok(b) = ready() else { return Access::None };
    match b.int("access", &[Val::L(&b.ctx)]).0 {
        2 => Access::All,
        1 => Access::Read,
        _ => Access::None,
    }
}

pub fn request_access() -> bool {
    ready().is_ok_and(|b| b.boolean("requestAccess", &[Val::L(&b.ctx)]))
}

pub fn albums() -> Result<Vec<Album>, String> {
    let b = ready()?;
    let (o, e) = b.obj("albums", &[Val::L(&b.ctx)]);
    let v = unpack_albums(&bytes_of(&b, o));
    match e {
        Some(e) if v.is_empty() => Err(e),
        _ => Ok(v),
    }
}

pub fn items(q: &Query) -> Result<Vec<Item>, String> {
    let b = ready()?;
    let folder = b.env.jstring(&q.folder).ok_or("no string")?;
    let (o, e) = b.obj("items", &[Val::L(&b.ctx), Val::L(&folder), Val::I(i32::from(q.trashed)), Val::Z(q.images), Val::Z(q.videos), Val::J(q.since_generation), Val::I(q.limit), Val::I(q.offset), Val::Z(q.oldest_first)]);
    let v = unpack_items(&bytes_of(&b, o));
    match e {
        Some(e) if v.is_empty() => Err(e),
        _ => Ok(v),
    }
}

pub fn item(kind: Kind, id: i64) -> Option<Item> {
    let b = ready().ok()?;
    let (o, _) = b.obj("item", &[Val::L(&b.ctx), Val::I(i32::from(kind == Kind::Video)), Val::J(id)]);
    unpack_items(&bytes_of(&b, o)).into_iter().next()
}

pub fn ids() -> Result<Vec<ItemId>, String> {
    let b = ready()?;
    let (o, e) = b.obj("ids", &[Val::L(&b.ctx)]);
    let v: Vec<ItemId> = o.map(|o| b.env.read_longs(&o)).unwrap_or_default().into_iter().map(|v| ItemId { kind: if v & 1 != 0 { Kind::Video } else { Kind::Image }, id: ((v as u64) >> 1) as i64 }).collect();
    match e {
        Some(e) if v.is_empty() => Err(e),
        _ => Ok(v),
    }
}

pub fn folder_path(folder: &str) -> String {
    let Ok(b) = ready() else { return String::new() };
    let Some(f) = b.env.jstring(folder) else { return String::new() };
    b.string("folderPath", &[Val::L(&f)])
}

pub fn scan(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let b = ready()?;
    let arr = b.env.strings(paths).ok_or("no array")?;
    let ok = b.env.s_boolean(&b.cls, c"scanWait", &sig("scanWait"), &[Val::L(&b.ctx), Val::L(&arr)]).unwrap_or(false);
    match b.after() {
        Some(e) if !ok => Err(e),
        _ if !ok => Err("the scan did not finish".into()),
        _ => Ok(()),
    }
}

pub fn generation() -> i64 {
    let Ok(b) = ready() else { return 0 };
    let g = b.env.s_long(&b.cls, c"generation", &sig("generation"), &[Val::L(&b.ctx)]).unwrap_or(0);
    let _ = b.after();
    g
}

pub fn version() -> String {
    ready().map(|b| b.string("version", &[Val::L(&b.ctx)])).unwrap_or_default()
}

pub fn uri(kind: Kind, id: i64) -> String {
    ready().map(|b| b.string("uri", &[Val::I(i32::from(kind == Kind::Video)), Val::J(id)])).unwrap_or_default()
}

pub fn open_external(_cx: &mut rdil_ui::Cx, kind: Kind, id: i64) -> bool {
    let mime = item(kind, id).map(|i| i.mime).unwrap_or_default();
    let Ok(b) = ready() else { return false };
    let Some(m) = b.env.jstring(&mime) else { return false };
    b.boolean("openExternal", &[Val::L(&b.ctx), Val::I(i32::from(kind == Kind::Video)), Val::J(id), Val::L(&m)])
}

pub fn share(list: &[Item], title: &str) -> bool {
    if list.is_empty() {
        return false;
    }
    let Ok(b) = ready() else { return false };
    let (Some((k, i, _, _)), Some(t)) = (b.batch(list, false, false), b.env.jstring(title)) else { return false };
    b.boolean("share", &[Val::L(&b.ctx), Val::L(&k), Val::L(&i), Val::L(&t)])
}

fn picture(name: &str, kind: Kind, id: i64, w: i32, h: i32) -> Result<(Vec<u8>, i32, i32), String> {
    let b = ready()?;
    let (o, e) = b.obj(name, &[Val::L(&b.ctx), Val::I(i32::from(kind == Kind::Video)), Val::J(id), Val::I(w), Val::I(h)]);
    b.bitmap(o).map_err(|why| e.unwrap_or(why))
}

pub fn thumbnail(kind: Kind, id: i64, w: i32, h: i32) -> Result<(Vec<u8>, i32, i32), String> {
    picture("thumbnail", kind, id, w, h)
}

pub fn decode(kind: Kind, id: i64, max_w: i32, max_h: i32) -> Result<(Vec<u8>, i32, i32), String> {
    picture("decode", kind, id, max_w, max_h)
}

fn counted(r: (i32, Option<String>)) -> (i32, String) {
    (r.0, r.1.unwrap_or_default())
}

pub fn trash(list: &[Item], trashed: bool) -> (i32, String) {
    if list.is_empty() {
        return (0, String::new());
    }
    let b = match ready() {
        Ok(b) => b,
        Err(e) => return (0, e),
    };
    let Some((k, i, _, _)) = b.batch(list, false, false) else { return (0, "no arrays".into()) };
    counted(b.int("trash", &[Val::L(&b.ctx), Val::L(&k), Val::L(&i), Val::Z(trashed)]))
}

pub fn remove(list: &[Item]) -> (i32, String) {
    if list.is_empty() {
        return (0, String::new());
    }
    let b = match ready() {
        Ok(b) => b,
        Err(e) => return (0, e),
    };
    let Some((k, i, Some(p), _)) = b.batch(list, true, false) else { return (0, "no arrays".into()) };
    counted(b.int("remove", &[Val::L(&b.ctx), Val::L(&k), Val::L(&i), Val::L(&p)]))
}

pub fn move_to(list: &[Item], folder: &str) -> (i32, String) {
    let b = match ready() {
        Ok(b) => b,
        Err(e) => return (0, e),
    };
    let mut f = folder.to_string();
    if !f.is_empty() && !f.ends_with('/') {
        f.push('/');
    }
    let todo: Vec<Item> = list.iter().filter(|it| it.folder != f && !it.trashed).cloned().collect();
    if todo.is_empty() {
        return (0, String::new());
    }
    let (Some((k, i, Some(p), Some(n))), Some(fs)) = (b.batch(&todo, true, true), b.env.jstring(&f)) else { return (0, "no arrays".into()) };
    counted(b.int("move", &[Val::L(&b.ctx), Val::L(&k), Val::L(&i), Val::L(&p), Val::L(&n), Val::L(&fs)]))
}

pub fn watch_uris() -> Vec<String> {
    vec!["content://media/external/images/media".into(), "content://media/external/video/media".into()]
}
