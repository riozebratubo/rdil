//! Activity results (DIL's dil/support/dil_android_result.cpp): the system's document
//! picker, document creator, folder picker and camera, through DilResultActivity -- the
//! app's `result_activity` feature, which puts it in the APK and its manifest.
//!
//! A request is a number, the callback waiting under it on the frame thread, and a start()
//! of the Java activity, which answers through nativeResult() on whatever thread it is on;
//! the answer is posted to the frame thread. Each call answers false at once when the
//! bridge is not there (and then never calls `done`); otherwise `done` runs exactly once --
//! or never, when Android killed the process while the picker was up.

use crate::activity::{self, app_class, with_activity};
use crate::intents::content_uri_for;
use crate::loge;
use rdil_core::post::Poster;
use rdil_core::{PostHost, log};
use rdil_sys::android::jni::{Arg, Env, Global, Native, NativeEnv, Val};
use rdil_ui::Cx;
use rdil_ui::pick::{FolderRequest, OpenRequest, PickHost, PickResult, SaveRequest, answer};
use std::cell::RefCell;
use rdil_core::vecmap::VecMap;
use std::sync::{Arc, Mutex, OnceLock};

/// What an activity came back with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocResult {
    /// false: cancelled, or `error` says why
    pub ok: bool,
    /// open, capture: the local copy; create: the document's URI
    pub path: String,
    /// what the provider calls it ("backup.zip")
    pub display_name: String,
    /// empty for a plain cancel
    pub error: String,
}

type Done = Box<dyn FnOnce(&mut Cx, DocResult)>;

#[derive(Default)]
struct Waiting {
    next: i32,
    by_id: VecMap<i32, Done>,
}

thread_local! {
    static WAITING: RefCell<Waiting> = RefCell::new(Waiting::default());
}

/// The frame thread the answers go to: the newest screen's.
static POSTER: Mutex<Option<Poster<Cx>>> = Mutex::new(None);

#[derive(Clone, Copy)]
enum Kind {
    Open = 1,
    Create = 2,
    Capture = 3,
    /// the "mimes" carry the names to skip
    Tree = 4,
    /// paths and names come one a line
    OpenMany = 5,
}

const START: &std::ffi::CStr = c"(Landroid/app/Activity;IILjava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)V";

extern "system" fn native_result(e: NativeEnv, _: Arg, id: i32, ok: u8, path: Arg, name: Arg, error: Arg) {
    let env = e.env();
    let r = DocResult { ok: ok != 0, path: env.text(&path), display_name: env.text(&name), error: env.text(&error) };
    let poster = POSTER.lock().unwrap_or_else(|p| p.into_inner()).clone();
    if let Some(p) = poster {
        p.post(move |cx| {
            if let Some(done) = WAITING.with(|w| w.borrow_mut().by_id.remove(&id)) {
                done(cx, r);
            }
        });
    }
}

/// The class out of the APK's classes.dex, its native registered; None when the app did not
/// ask for it.
fn class(env: Env) -> Option<Arc<Global>> {
    static CLASS: OnceLock<Option<Arc<Global>>> = OnceLock::new();
    CLASS
        .get_or_init(|| {
            let Some(cls) = app_class(env, "dil.DilResultActivity") else {
                loge("activity results: no dil.DilResultActivity (the app's `result_activity` feature)");
                return None;
            };
            let native = Native::new(c"nativeResult", c"(IZLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V", native_result as extern "system" fn(_, _, _, _, _, _, _));
            // from the flag on, a result has somewhere to go
            if !env.loud().register(&*cls, &[native]) || !env.has_static(&*cls, c"start", START) || !env.s_set_boolean(&*cls, c"sNativeReady", true) {
                loge("activity results: DilResultActivity is not the one this build knows");
                return None;
            }
            Some(cls)
        })
        .clone()
}

fn begin(kind: Kind, path: &str, name: &str, mimes: &[String], uri: &str, done: Done) -> bool {
    let id = WAITING.with(|w| {
        let mut w = w.borrow_mut();
        w.next += 1;
        let id = w.next;
        w.by_id.insert(id, done);
        id
    });
    let ok = with_activity(|env, a| {
        let cls = class(env)?;
        let (jpath, jname, jmimes, juri) = (env.jstring(path)?, env.jstring(name)?, env.strings(mimes)?, env.jstring(uri)?);
        env.loud().s_void(&*cls, c"start", START, &[Val::L(&a.object), Val::I(id), Val::I(kind as i32), Val::L(&jpath), Val::L(&jname), Val::L(&jmimes), Val::L(&juri)]).then_some(())
    });
    let ok = ok.flatten().is_some();
    if !ok {
        WAITING.with(|w| w.borrow_mut().by_id.remove(&id));
    }
    ok
}

/// ACTION_OPEN_DOCUMENT for any of `mimes` (none: anything), the document chosen copied to
/// `dest` (empty: a file in the cache).
pub fn open_document(mimes: &[String], dest: &str, done: impl FnOnce(&mut Cx, DocResult) + 'static) -> bool {
    begin(Kind::Open, dest, "", mimes, "", Box::new(done))
}

/// Several: each copied into the cache under its own name, made safe. The answer's path
/// holds their paths and its name their names, one a line.
pub fn open_documents(mimes: &[String], done: impl FnOnce(&mut Cx, DocResult) + 'static) -> bool {
    begin(Kind::OpenMany, "", "", mimes, "", Box::new(done))
}

/// ACTION_CREATE_DOCUMENT, and `source` copied into what the person chose.
pub fn create_document(name: &str, mime: &str, source: &str, done: impl FnOnce(&mut Cx, DocResult) + 'static) -> bool {
    begin(Kind::Create, source, name, &[mime.to_string()], "", Box::new(done))
}

/// ACTION_OPEN_DOCUMENT_TREE: the folder's whole tree copied into `dest` (emptied first),
/// leaving out entries named in `skip` at any depth.
pub fn open_document_tree(dest: &str, skip: &[String], done: impl FnOnce(&mut Cx, DocResult) + 'static) -> bool {
    begin(Kind::Tree, dest, "", skip, "", Box::new(done))
}

/// ACTION_IMAGE_CAPTURE into a path under the files directory (through the FileProvider,
/// so `file_provider` is needed too). The answer's path is the absolute one.
pub fn capture_photo(path_under_files_dir: &str, done: impl FnOnce(&mut Cx, DocResult) + 'static) -> bool {
    let files = activity::files_dir();
    if files.is_empty() || path_under_files_dir.is_empty() || path_under_files_dir.contains("..") {
        return false;
    }
    let Some(uri) = content_uri_for(path_under_files_dir) else { return false };
    begin(Kind::Capture, &format!("{}/{path_under_files_dir}", files.trim_end_matches('/')), "", &[], &uri, Box::new(done))
}

/// The pickers a .dil's FileDialog and FolderDialog reach.
struct Picker {
    poster: Poster<Cx>,
}

fn to_pick(r: DocResult) -> PickResult {
    PickResult { ok: r.ok, path: r.path, name: r.display_name, error: r.error, paths: Vec::new() }
}

/// The several files of an OpenMany: one path a line (a name the Java side made safe holds
/// no line break).
fn to_picks(r: DocResult) -> PickResult {
    let mut p = to_pick(r);
    if p.ok {
        p.paths = p.path.lines().filter(|l| !l.is_empty()).map(str::to_string).collect();
        p.ok = !p.paths.is_empty();
        p.path = p.paths.first().cloned().unwrap_or_default();
        p.name = p.name.lines().next().unwrap_or("").to_string();
    }
    p
}

impl PickHost for Picker {
    fn open_file(&mut self, q: &OpenRequest, ticket: u32) -> bool {
        if q.multiple {
            return open_documents(&q.mime_types, move |cx, r| answer(cx, ticket, to_picks(r)));
        }
        open_document(&q.mime_types, &q.dest_path, move |cx, r| answer(cx, ticket, to_pick(r)))
    }

    fn save_file(&mut self, q: &SaveRequest, ticket: u32) -> bool {
        // Android's document creator hands back a document, never a path the app could
        // write itself (FileDialog's way): say so, as an answer
        if q.source_path.is_empty() {
            self.poster.post(move |cx| answer(cx, ticket, PickResult { error: "saving on Android needs FileDialog.sourceFile: there is no path to hand out".into(), ..PickResult::default() }));
            return true;
        }
        let mime = if q.mime_type.is_empty() { "application/octet-stream" } else { &q.mime_type };
        create_document(&q.suggested_name, mime, &q.source_path, move |cx, r| answer(cx, ticket, to_pick(r)))
    }

    fn pick_folder(&mut self, q: &FolderRequest, ticket: u32) -> bool {
        open_document_tree(&q.dest_dir, &q.skip_names, move |cx, r| answer(cx, ticket, to_pick(r)))
    }

    fn capture_photo(&mut self, path_under_files_dir: &str, ticket: u32) -> bool {
        capture_photo(path_under_files_dir, move |cx, r| answer(cx, ticket, to_pick(r)))
    }

    fn can_capture_photo(&self) -> bool {
        true
    }
}

pub(crate) fn install(cx: &mut Cx) {
    let poster = cx.posted().poster();
    *POSTER.lock().unwrap_or_else(|p| p.into_inner()) = Some(poster);
    rdil_ui::pick::HOST.set(|cx| Box::new(Picker { poster: cx.posted().poster() }));
    log::debug("rdil", "pickers installed");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_files_come_one_a_line() {
        let p = to_picks(DocResult { ok: true, path: "/c/a\n/c/b".into(), display_name: "a\nb".into(), error: String::new() });
        assert_eq!((p.ok, p.path.as_str(), p.name.as_str(), p.paths.len()), (true, "/c/a", "a", 2));
    }
}
