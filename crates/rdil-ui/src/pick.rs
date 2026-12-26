//! The platform's file, save and folder pickers, as a host offers them (dil_pick.h).
//!
//! A host that has them says so with [`set_host`]: the requests go to it, and it answers
//! later -- the person takes their time -- with [`answer`] and the ticket it was given.
//! With no host (a test, a host that has none yet) every request says false at once, and
//! what asked takes that as "no dialog here". The Windows, Android and other hosts bring
//! theirs (R9 on).

use crate::cx::Cx;

/// A name filter as the pickers take it: "Images" and its patterns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileFilter {
    pub label: String,
    pub patterns: Vec<String>,
}

/// What a picker came back with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickResult {
    /// false: cancelled, or `error` says why
    pub ok: bool,
    /// a local file (see the requests), or a document URI when saving on Android
    pub path: String,
    /// the name the person saw ("backup.zip")
    pub name: String,
    /// empty for a plain cancel
    pub error: String,
    /// OpenRequest::multiple: every file picked, `path` the first of them; otherwise empty
    pub paths: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct OpenRequest {
    pub title: String,
    /// Android; empty is any
    pub mime_types: Vec<String>,
    /// desktop; empty is all files
    pub filters: Vec<FileFilter>,
    /// Where the chosen file is copied. Empty: on Android a copy in the app's cache
    /// directory; on the desktop the chosen file itself, not copied.
    pub dest_path: String,
    /// more than one may be picked (ExistingFiles)
    pub multiple: bool,
    /// The folder the dialog opens in (a local path), where the platform's dialog can be
    /// told: Windows, Linux, macOS. Empty: where it last was.
    pub start_dir: String,
}

#[derive(Clone, Debug, Default)]
pub struct SaveRequest {
    pub title: String,
    pub suggested_name: String,
    pub mime_type: String,
    pub filters: Vec<FileFilter>,
    /// Copied to where the person chose. Empty: on the desktop nothing is copied and the
    /// answer's path is the place, for the caller to write (FileDialog); Android
    /// answers not ok with an error saying so.
    pub source_path: String,
    /// FileDialog.DontConfirmOverwrite clears it
    pub confirm_overwrite: bool,
    /// defaultSuffix, without its dot
    pub default_suffix: String,
    /// The folder the dialog opens in, as OpenRequest's. A suggested_name that is a
    /// whole path opens in its own folder instead.
    pub start_dir: String,
}

/// A folder, picked whole: the answer's path is a local directory (on Android a copy of
/// the tree made under `dest_dir`).
#[derive(Clone, Debug, Default)]
pub struct FolderRequest {
    pub title: String,
    pub dest_dir: String,
    /// Android: entries with these names, at any depth, are not copied
    pub skip_names: Vec<String>,
    /// The folder the dialog opens in, as OpenRequest's.
    pub start_dir: String,
    /// The word on the button that takes the folder, where the dialog has one to set
    /// (Windows, Linux, macOS). Empty: the platform's own.
    pub accept_label: String,
}

/// What a host that has pickers does with a request: shows its dialog and says true, and
/// answers later with [`answer`] and `ticket`; or says false at once when it cannot.
pub trait PickHost {
    fn open_file(&mut self, req: &OpenRequest, ticket: u32) -> bool;
    fn save_file(&mut self, req: &SaveRequest, ticket: u32) -> bool;
    fn pick_folder(&mut self, req: &FolderRequest, ticket: u32) -> bool;
    /// The camera, a picture into `path_under_files_dir` (CAMERA): Android's camera app,
    /// Windows' first camera through Media Foundation. False where there is none.
    fn capture_photo(&mut self, _path_under_files_dir: &str, _ticket: u32) -> bool {
        false
    }
    fn can_capture_photo(&self) -> bool {
        false
    }
}

/// What a native body asked with a callback (DIL's PickDone): run with the answer.
type Done = Box<dyn FnOnce(&mut Cx, PickResult)>;

/// The context's pickers: the host's, the tickets handed out, the answers come back.
#[derive(Default)]
pub(crate) struct Picks {
    host: Option<Box<dyn PickHost>>,
    serial: u32,
    /// answers the host gave, delivered at the top of the next frame
    pub(crate) answers: Vec<(u32, PickResult)>,
    /// the tickets a native body's call is waiting on, and what it runs then
    callbacks: Vec<(u32, Done)>,
}

impl std::fmt::Debug for Picks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picks").field("host", &self.host.is_some()).field("serial", &self.serial).field("callbacks", &self.callbacks.len()).finish()
    }
}

/// How a host gives its pickers, made when the first is asked for: an app with no picker has
/// none of their code.
pub static HOST: rdil_core::used::Late<fn(&mut Cx) -> Box<dyn PickHost>> = rdil_core::used::Late::new();

fn host(cx: &mut Cx) -> Option<&mut Box<dyn PickHost>> {
    if cx.picks.host.is_none()
        && let Some(make) = HOST.get()
    {
        let h = make(cx);
        cx.picks.host = Some(h);
    }
    cx.picks.host.as_mut()
}

/// ...and this context's at once (a test's, or a host's that needs its own state).
pub fn set_host(cx: &mut Cx, host: Option<Box<dyn PickHost>>) {
    cx.picks.host = host;
}

pub fn can_pick(cx: &Cx) -> bool {
    cx.picks.host.is_some() || HOST.get().is_some()
}

pub(crate) fn next_ticket(cx: &mut Cx) -> u32 {
    cx.picks.serial = cx.picks.serial.wrapping_add(1).max(1);
    cx.picks.serial
}

pub(crate) fn open_file_ticket(cx: &mut Cx, req: &OpenRequest, ticket: u32) -> bool {
    host(cx).is_some_and(|h| h.open_file(req, ticket))
}

pub(crate) fn save_file_ticket(cx: &mut Cx, req: &SaveRequest, ticket: u32) -> bool {
    host(cx).is_some_and(|h| h.save_file(req, ticket))
}

pub(crate) fn pick_folder_ticket(cx: &mut Cx, req: &FolderRequest, ticket: u32) -> bool {
    host(cx).is_some_and(|h| h.pick_folder(req, ticket))
}

/// One of the pickers from native code (dil_pick.h's open_file / save_file / pick_folder
/// / capture_photo): `done` runs on the frame thread with the answer, at the top of a later
/// frame. False (and `done` dropped) when there is no such picker here.
fn ask(cx: &mut Cx, done: Done, go: impl FnOnce(&mut Cx, u32) -> bool) -> bool {
    let ticket = next_ticket(cx);
    if !go(cx, ticket) {
        return false;
    }
    cx.picks.callbacks.push((ticket, done));
    true
}

pub fn open_file(cx: &mut Cx, req: &OpenRequest, done: impl FnOnce(&mut Cx, PickResult) + 'static) -> bool {
    ask(cx, Box::new(done), |cx, t| host(cx).is_some_and(|h| h.open_file(req, t)))
}

pub fn save_file(cx: &mut Cx, req: &SaveRequest, done: impl FnOnce(&mut Cx, PickResult) + 'static) -> bool {
    ask(cx, Box::new(done), |cx, t| host(cx).is_some_and(|h| h.save_file(req, t)))
}

pub fn pick_folder(cx: &mut Cx, req: &FolderRequest, done: impl FnOnce(&mut Cx, PickResult) + 'static) -> bool {
    ask(cx, Box::new(done), |cx, t| host(cx).is_some_and(|h| h.pick_folder(req, t)))
}

/// The camera, into `path_under_files_dir` (relative to the app's files directory, as
/// Android's FileProvider paths are). The answer's path is the absolute one.
pub fn capture_photo(cx: &mut Cx, path_under_files_dir: &str, done: impl FnOnce(&mut Cx, PickResult) + 'static) -> bool {
    if path_under_files_dir.is_empty() || path_under_files_dir.contains("..") {
        return false;
    }
    ask(cx, Box::new(done), |cx, t| host(cx).is_some_and(|h| h.capture_photo(path_under_files_dir, t)))
}

/// Whether there is a camera to ask: a screen hides a "Take a picture" it cannot serve.
pub fn can_capture_photo(cx: &mut Cx) -> bool {
    host(cx).is_some_and(|h| h.can_capture_photo())
}

/// The answers a native body's call is waiting for, each run with its own (before the
/// FileDialogs take theirs).
pub(crate) fn deliver_callbacks(cx: &mut Cx) {
    if cx.picks.callbacks.is_empty() {
        return;
    }
    let answers = std::mem::take(&mut cx.picks.answers);
    for (ticket, r) in answers {
        match cx.picks.callbacks.iter().position(|c| c.0 == ticket) {
            Some(i) => {
                let (_, done) = cx.picks.callbacks.remove(i);
                done(cx, r);
            }
            None => cx.picks.answers.push((ticket, r)),
        }
    }
}

/// The host's answer to the request it was given `ticket` for: delivered to what asked at
/// the top of the next frame (on the frame thread, as DIL's PickDone is).
pub fn answer(cx: &mut Cx, ticket: u32, result: PickResult) {
    cx.picks.answers.push((ticket, result));
    cx.tree.want_next_frame();
}

/// The defaultSuffix: `name` with `.suffix` added when the file name has no dot
/// of its own -- the chosen filter's extension instead, when its first pattern is a plain
/// `*.ext`.
pub fn with_default_suffix(name: &str, suffix: &str, chosen: Option<&FileFilter>) -> String {
    let mut want = suffix.trim_start_matches('.').to_string();
    if want.is_empty() || name.is_empty() {
        return name.to_string();
    }
    // The last part of a path: a folder's dot is not the file's extension.
    let base = name.rfind(['/', '\\']).map_or(0, |s| s + 1);
    // Any dot in the file name counts, : "notes." and
    // ".profile" are kept as typed.
    if name.rfind('.').is_some_and(|dot| dot >= base) {
        return name.to_string();
    }
    if base >= name.len() {
        return name.to_string(); // a folder, not a file name
    }
    if let Some(p) = chosen.and_then(|c| c.patterns.first())
        && p.len() > 2
        && p.starts_with("*.")
        && !p[2..].contains(['*', '?', '['])
    {
        want = p[2..].to_string();
    }
    format!("{name}.{want}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_default_suffix_goes_on_a_name_with_no_dot() {
        let zip = FileFilter { label: "Zip".into(), patterns: vec!["*.zip".into()] };
        assert_eq!(with_default_suffix("notes", ".txt", None), "notes.txt");
        assert_eq!(with_default_suffix("notes", "txt", Some(&zip)), "notes.zip");
        assert_eq!(with_default_suffix("notes.", "txt", None), "notes.");
        assert_eq!(with_default_suffix("a.d/notes", "txt", None), "a.d/notes.txt");
        assert_eq!(with_default_suffix("dir/", "txt", None), "dir/");
        assert_eq!(with_default_suffix("notes", "", None), "notes");
    }

    // DIL's tests/controls-pick/pick-test.cpp, suffixes(): the defaultSuffix rule
    // (review 2026-11-21d #2, #3).
    #[test]
    fn pick_test_suffixes() {
        let f = |l: &str, p: &[&str]| FileFilter { label: l.into(), patterns: p.iter().map(|s| s.to_string()).collect() };
        let (zip, any, two) = (f("Zip", &["*.zip"]), f("All", &["*.*"]), f("Logs", &["*.log", "*.txt"]));
        assert_eq!(with_default_suffix("backup", "adbk", None), "backup.adbk", "no extension: the suffix");
        assert_eq!(with_default_suffix("backup", ".adbk", None), "backup.adbk", "a leading dot is dropped");
        assert_eq!(with_default_suffix("Report.ZIP", "zip", None), "Report.ZIP", "any case: kept");
        assert_eq!(with_default_suffix("photo.png", "jpg", None), "photo.png", "another extension: kept");
        assert_eq!(with_default_suffix("notes.", "txt", None), "notes.", "a dot already: kept");
        assert_eq!(with_default_suffix("backup", "", None), "backup", "no suffix: nothing added");
        assert_eq!(with_default_suffix("", "zip", None), "", "no name: nothing to add to");
        assert_eq!(with_default_suffix("backup", "adbk", Some(&zip)), "backup.zip", "the chosen filter's comes first");
        assert_eq!(with_default_suffix("backup", "adbk", Some(&any)), "backup.adbk", "a filter with none to give: the suffix");
        assert_eq!(with_default_suffix("app", "log", Some(&two)), "app.log", "the filter's first pattern");
        assert_eq!(with_default_suffix("C:\\dir.d\\log", "log", None), "C:\\dir.d\\log.log", "a folder's dot does not count");
        assert_eq!(with_default_suffix("/home/a.b/log", "log", None), "/home/a.b/log.log", "nor with slashes");
        assert_eq!(with_default_suffix("C:\\dir\\", "log", None), "C:\\dir\\", "a folder gets none");
    }
}
