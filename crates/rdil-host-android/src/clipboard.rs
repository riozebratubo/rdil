//! The system clipboard (DIL's dil_android.cpp clipboard_text and
//! dil/platform/dil_clipboard_android.cpp), over ClipboardManager: text, pictures, files,
//! HTML and any MIME type.
//!
//! A picture or a file on Android's clipboard is a content:// URI. Reading one copies it (a
//! picture into memory, a file into the cache); writing one copies the file under
//! files/dil_clipboard/ and hands out the FileProvider's URI for it. The system grants
//! whoever pastes it read access.

use crate::activity::{cache_dir, files_dir, with_context};
use crate::intents::{content_uri_for, parse_uri};
use rdil_sys::android::jni::{Env, Obj, Ref, Val};
use rdil_ui::screen::{ClipImage, ClipboardHost};
use std::io::Write;
use std::path::Path;

pub struct Clipboard;

/// The env, the Context, the ClipboardManager and the ContentResolver.
struct Clip<'a> {
    env: Env,
    ctx: &'a dyn Ref,
    cm: Obj,
    cr: Obj,
}

const GET_URI: &std::ffi::CStr = c"()Landroid/net/Uri;";

/// At most this much of a clip is held in memory: a picture or text is a few megabytes, and
/// an app that asked for the bytes would otherwise be taken down by a clip of a gigabyte.
const MAX_IN_MEMORY: usize = 64 << 20;

fn with_clip<R>(f: impl FnOnce(&Clip<'_>) -> Option<R>) -> Option<R> {
    with_context(|env, ctx| {
        let env = env.loud();
        let name = env.jstring("clipboard")?;
        let cm = env.obj(ctx, c"getSystemService", c"(Ljava/lang/String;)Ljava/lang/Object;", &[Val::L(&name)])?;
        let cr = env.obj(ctx, c"getContentResolver", c"()Landroid/content/ContentResolver;", &[])?;
        f(&Clip { env, ctx, cm, cr })
    })
    .flatten()
}

impl Clip<'_> {
    fn primary(&self) -> Option<Obj> {
        self.env.obj(&self.cm, c"getPrimaryClip", c"()Landroid/content/ClipData;", &[])
    }

    fn item(&self, clip: &Obj, i: i32) -> Option<Obj> {
        self.env.obj(clip, c"getItemAt", c"(I)Landroid/content/ClipData$Item;", &[Val::I(i)])
    }

    fn count(&self, clip: &Obj) -> i32 {
        self.env.int(clip, c"getItemCount", c"()I", &[]).unwrap_or(0)
    }

    fn first(&self) -> Option<Obj> {
        let clip = self.primary()?;
        if self.count(&clip) > 0 { self.item(&clip, 0) } else { None }
    }

    /// The first item as text, whatever it is.
    fn text(&self) -> Option<String> {
        let cs = self.env.obj(&self.first()?, c"coerceToText", c"(Landroid/content/Context;)Ljava/lang/CharSequence;", &[Val::L(self.ctx)])?;
        Some(self.env.text_of(&cs))
    }

    /// The primary clip's items' URIs, with their types: at most 200, each of them a local
    /// reference until the call ends (ART's table holds 512).
    fn uris(&self) -> Vec<(Obj, String)> {
        let Some(clip) = self.primary() else { return Vec::new() };
        (0..self.count(&clip).min(200))
            .filter_map(|i| {
                let uri = self.env.obj(&self.item(&clip, i)?, c"getUri", GET_URI, &[])?;
                let ty = self.env.obj(&self.cr, c"getType", c"(Landroid/net/Uri;)Ljava/lang/String;", &[Val::L(&uri)]).map(|t| self.env.text(&t)).unwrap_or_default();
                Some((uri, ty))
            })
            .collect()
    }

    /// What the clip says it holds: the description, not the clip itself, whose reading
    /// shows Android 12's "pasted from" toast.
    fn types(&self) -> Vec<String> {
        let Some(d) = self.env.obj(&self.cm, c"getPrimaryClipDescription", c"()Landroid/content/ClipDescription;", &[]) else { return Vec::new() };
        let n = self.env.int(&d, c"getMimeTypeCount", c"()I", &[]).unwrap_or(0);
        (0..n).filter_map(|i| self.env.obj(&d, c"getMimeType", c"(I)Ljava/lang/String;", &[Val::I(i)])).map(|t| self.env.text(&t)).filter(|t| !t.is_empty()).collect()
    }

    /// A URI's bytes, a chunk at a time, until `sink` says no. Whether there were any and
    /// all were taken.
    fn read(&self, uri: &Obj, sink: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        let Some(input) = self.env.obj(&self.cr, c"openInputStream", c"(Landroid/net/Uri;)Ljava/io/InputStream;", &[Val::L(uri)]) else { return false };
        let Some(buf) = self.env.zeroed_bytes(65536) else { return false };
        let (mut total, mut ok) = (0usize, true);
        while let Some(k) = self.env.int(&input, c"read", c"([B)I", &[Val::L(&buf)]).filter(|k| *k > 0) {
            total += k as usize;
            if !sink(&self.env.read_bytes(&buf, k as usize)) {
                ok = false;
                break;
            }
        }
        self.env.void(&input, c"close", c"()V", &[]);
        ok && total > 0
    }

    fn read_to_memory(&self, uri: &Obj) -> Option<Vec<u8>> {
        let mut v = Vec::new();
        let ok = self.read(uri, &mut |b| {
            v.extend_from_slice(b);
            v.len() <= MAX_IN_MEMORY
        });
        ok.then_some(v)
    }

    fn set(&self, clip: &Obj) -> bool {
        self.env.void(&self.cm, c"setPrimaryClip", c"(Landroid/content/ClipData;)V", &[Val::L(clip)])
    }

    fn set_text(&self, text: &str) -> Option<()> {
        let (label, text) = (self.env.jstring("text")?, self.env.jstring(text)?);
        let cls = self.env.class(c"android/content/ClipData")?;
        let clip = self.env.s_obj(&cls, c"newPlainText", c"(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;", &[Val::L(&label), Val::L(&text)])?;
        self.set(&clip).then_some(())
    }

    /// URIs onto the clipboard, as one clip.
    fn put(&self, uris: &[String], label: &str) -> Option<()> {
        let env = self.env;
        let cd = env.class(c"android/content/ClipData")?;
        let (label, first) = (env.jstring(label)?, parse_uri(env, uris.first()?)?);
        let clip = env.s_obj(&cd, c"newUri", c"(Landroid/content/ContentResolver;Ljava/lang/CharSequence;Landroid/net/Uri;)Landroid/content/ClipData;", &[Val::L(&self.cr), Val::L(&label), Val::L(&first)])?;
        let item_cls = env.class(c"android/content/ClipData$Item")?;
        for u in &uris[1..] {
            if let Some(u) = parse_uri(env, u)
                && let Some(item) = env.new_object(&item_cls, c"(Landroid/net/Uri;)V", &[Val::L(&u)])
            {
                env.void(&clip, c"addItem", c"(Landroid/content/ContentResolver;Landroid/content/ClipData$Item;)V", &[Val::L(&self.cr), Val::L(&item)]);
            }
        }
        self.set(&clip).then_some(())
    }
}

/// Everything under files/dil_clipboard/ that is not in `keep` (paths under the files
/// directory), and the folders left empty: a new clip replaces the old one, so what the old
/// one pointed at is not wanted.
fn prune(keep: &[String]) {
    fn walk(files: &str, rel: &str, keep: &[String]) {
        let Ok(rd) = std::fs::read_dir(format!("{files}/{rel}")) else { return };
        for e in rd.flatten() {
            let r = format!("{rel}/{}", e.file_name().to_string_lossy());
            if e.path().is_dir() {
                walk(files, &r, keep);
                let _ = std::fs::remove_dir(e.path()); // only if it came out empty
            } else if !keep.contains(&r) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let files = files_dir();
    if !files.is_empty() {
        walk(&files, "dil_clipboard", keep);
    }
}

/// A file where the FileProvider serves it: itself when it is under the files directory,
/// else a copy under files/dil_clipboard/. `slot` is its place in the clip: every file after
/// the first goes under a folder of its own, so two of one name do not share a URI. The
/// path under the files directory, and the URI.
fn provided(path: &str, slot: usize) -> Option<(String, String)> {
    let files = files_dir();
    let under = match path.strip_prefix(&files).and_then(|r| r.strip_prefix('/')) {
        Some(rel) => rel.to_string(),
        None => {
            let dir = if slot > 0 { format!("dil_clipboard/{slot}") } else { "dil_clipboard".to_string() };
            let _ = std::fs::create_dir_all(format!("{files}/{dir}"));
            let under = format!("{dir}/{}", path.rsplit('/').next().unwrap_or(path));
            std::fs::copy(path, format!("{files}/{under}")).ok()?;
            under
        }
    };
    let uri = content_uri_for(&under)?;
    Some((under, uri))
}

impl ClipboardHost for Clipboard {
    fn read_text(&mut self) -> Option<String> {
        with_clip(|c| Some(c.text().unwrap_or_default()))
    }

    fn write_text(&mut self, text: &str) {
        with_clip(|c| c.set_text(text));
    }

    fn has_image(&mut self) -> bool {
        with_clip(|c| Some(c.types().iter().any(|t| t.starts_with("image/")))).unwrap_or(false)
    }

    fn read_image(&mut self) -> Option<ClipImage> {
        with_clip(|c| c.uris().iter().filter(|u| u.1.starts_with("image/")).find_map(|u| c.read_to_memory(&u.0)).map(ClipImage::Encoded))
    }

    fn write_image(&mut self, path: &str, _: &[u8], _: &[u8], _: i32, _: i32) -> bool {
        let Some((under, uri)) = provided(path, 0) else {
            rdil_core::log::warning("rdil", &format!("Clipboard.setImage: no FileProvider URI for {path}"));
            return false;
        };
        let ok = with_clip(|c| c.put(&[uri], "image")).is_some();
        if ok {
            prune(&[under]);
        }
        ok
    }

    fn read_files(&mut self) -> Vec<String> {
        let dir = format!("{}/dil_clipboard", cache_dir());
        with_clip(|c| {
            let uris = c.uris();
            if uris.is_empty() {
                return None;
            }
            let _ = std::fs::create_dir_all(&dir);
            // copies an earlier read left, an hour old or more: the cache is the system's
            // to clear, but not before it needs to
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let old = e.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > 3600);
                if old {
                    let _ = std::fs::remove_file(e.path());
                }
            }
            let mut out = Vec::new();
            for (i, (uri, _)) in uris.iter().enumerate() {
                let name = c.env.string(uri, c"getLastPathSegment", &[]).unwrap_or_default().replace(['/', ':'], "_");
                let name = if name.is_empty() { format!("item{}", i + 1) } else { name };
                // straight to the file, in chunks: a clip of videos is not held in memory
                let to = format!("{dir}/{}_{name}", i + 1);
                let Ok(mut f) = std::fs::File::create(&to) else { continue };
                if c.read(uri, &mut |b| f.write_all(b).is_ok()) {
                    out.push(to);
                } else {
                    let _ = std::fs::remove_file(&to);
                }
            }
            Some(out)
        })
        .unwrap_or_default()
    }

    fn write_files(&mut self, paths: &[String]) -> bool {
        let mut got: Vec<(String, String)> = Vec::new();
        for p in paths {
            got.extend(provided(p, got.len()));
        }
        let (unders, uris): (Vec<String>, Vec<String>) = got.into_iter().unzip();
        let ok = !uris.is_empty() && with_clip(|c| c.put(&uris, "files")).is_some();
        if ok {
            prune(&unders);
        }
        ok
    }

    fn read_html(&mut self) -> String {
        with_clip(|c| c.env.string(&c.first()?, c"getHtmlText", &[])).unwrap_or_default()
    }

    fn write_html(&mut self, html: &str, plain: &str) -> bool {
        let ok = with_clip(|c| {
            let env = c.env;
            let cd = env.class(c"android/content/ClipData")?;
            let (label, plain, html) = (env.jstring("html")?, env.jstring(if plain.is_empty() { html } else { plain })?, env.jstring(html)?);
            let clip = env.s_obj(&cd, c"newHtmlText", c"(Ljava/lang/CharSequence;Ljava/lang/CharSequence;Ljava/lang/String;)Landroid/content/ClipData;", &[Val::L(&label), Val::L(&plain), Val::L(&html)])?;
            c.set(&clip).then_some(())
        })
        .is_some();
        if ok {
            prune(&[]); // a clip of text: no file of an earlier one is wanted
        }
        ok
    }

    fn formats(&mut self) -> Vec<String> {
        with_clip(|c| Some(c.types())).unwrap_or_default()
    }

    fn read_data(&mut self, mime: &str) -> Vec<u8> {
        if mime == "text/html" {
            return self.read_html().into_bytes();
        }
        with_clip(|c| {
            if mime == "text/plain" {
                return c.text().map(String::into_bytes);
            }
            // An item whose URI the resolver types so, or -- when the clip's own description
            // names the type, as write_data's does -- its first: a file the provider serves
            // is typed by its name, not by what the clip says.
            let uris = c.uris();
            let described = c.types().iter().any(|t| t == mime);
            let (uri, _) = uris.iter().enumerate().find(|(i, u)| u.1 == mime || (described && *i == 0))?.1;
            c.read_to_memory(uri)
        })
        .unwrap_or_default()
    }

    fn write_data(&mut self, mime: &str, bytes: &[u8]) -> bool {
        if mime == "text/html" {
            return self.write_html(&String::from_utf8_lossy(bytes), "");
        }
        if mime == "text/plain" {
            let ok = with_clip(|c| c.set_text(&String::from_utf8_lossy(bytes))).is_some();
            if ok {
                prune(&[]);
            }
            return ok;
        }
        // the bytes into a file the FileProvider serves, named for the type
        let files = files_dir();
        let under = format!("dil_clipboard/data_{}", mime.replace(['/', '+', ';', ' '], "_"));
        let _ = std::fs::create_dir_all(Path::new(&files).join("dil_clipboard"));
        if std::fs::write(format!("{files}/{under}"), bytes).is_err() {
            return false;
        }
        let Some(uri) = content_uri_for(&under) else { return false };
        // a clip whose description names the type
        let ok = with_clip(|c| {
            let env = c.env;
            let (label, types, uri) = (env.jstring("data")?, env.strings(&[mime])?, parse_uri(env, &uri)?);
            let desc = env.new_object(&env.class(c"android/content/ClipDescription")?, c"(Ljava/lang/CharSequence;[Ljava/lang/String;)V", &[Val::L(&label), Val::L(&types)])?;
            let item = env.new_object(&env.class(c"android/content/ClipData$Item")?, c"(Landroid/net/Uri;)V", &[Val::L(&uri)])?;
            let clip = env.new_object(&env.class(c"android/content/ClipData")?, c"(Landroid/content/ClipDescription;Landroid/content/ClipData$Item;)V", &[Val::L(&desc), Val::L(&item)])?;
            c.set(&clip).then_some(())
        })
        .is_some();
        if ok {
            prune(&[under]);
        }
        ok
    }
}
