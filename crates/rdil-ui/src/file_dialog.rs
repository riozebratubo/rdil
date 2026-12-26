//! The native half of the FileDialog and FolderDialog controls (dil_file_dialog.h): 
//! nameFilters read into the pickers' requests (pick.rs), and the answer handed back to
//! the control that asked -- or to nobody, when it has gone or asked again meanwhile.
//!
//! The control gives a [`Fire`] for its own function (D59), called with no arguments when
//! the answer is in; that function reads it with [`outcome`]. Answers come from the host
//! some frames later and are delivered at the top of a frame ([`deliver`]).

use crate::call::{Call, call};
use crate::cx::Cx;
use crate::input::{Dispatch, Fire};
use crate::item::ItemId;
use crate::pick::{self, FileFilter, FolderRequest, OpenRequest, PickResult, SaveRequest};

/// What the platform's dialog came back with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub ok: bool,
    /// the file (the first, when several were picked)
    pub path: String,
    /// every file picked; `path` alone unless OpenFiles
    pub paths: Vec<String>,
    /// why it failed; empty for a plain cancel
    pub error: String,
}

/// Requests still waiting for an answer: the control, which of its requests this is (a
/// second open() supersedes the first's answer), and what it runs; and the outcomes
/// handed over, for the control to read.
#[derive(Debug, Default)]
pub(crate) struct FileDialogs {
    waiting: Vec<(ItemId, u32, Fire)>,
    outcomes: Vec<(ItemId, Outcome)>,
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_ascii_whitespace())
}

fn split_patterns(s: &str) -> Vec<String> {
    s.split([' ', ';', ',']).filter(|p| !p.is_empty()).map(str::to_string).collect()
}

/// nameFilters: "Zip files (*.zip)", "Images (*.png *.jpg)", "All files (*)". A
/// filter with no parenthesised patterns is taken as a pattern list itself.
pub fn parse_filters(name_filters: &[String]) -> Vec<FileFilter> {
    let mut out = Vec::new();
    for raw in name_filters {
        let f = trim(raw);
        let mut ff = FileFilter::default();
        match (f.rfind('('), f.rfind(')')) {
            (Some(open), Some(close)) if close > open => {
                ff.label = trim(&f[..open]).to_string();
                ff.patterns = split_patterns(&f[open + 1..close]);
                if ff.label.is_empty() {
                    ff.label = f.to_string();
                }
            }
            _ => {
                ff.label = f.to_string();
                ff.patterns = split_patterns(f);
            }
        }
        // "*" is every file; Windows spells it "*.*".
        for p in &mut ff.patterns {
            if p == "*" {
                *p = "*.*".to_string();
            }
        }
        if !ff.patterns.is_empty() {
            out.push(ff);
        }
    }
    out
}

/// The MIME types Android's picker filters by, from the filters' extensions; empty
/// (anything) when one of them is "*" or an extension this table does not know -- better
/// to offer too much than to hide the file asked for.
pub fn mime_types_for(filters: &[FileFilter]) -> Vec<String> {
    const MIME: [(&str, &str); 12] = [
        ("zip", "application/zip"),
        ("pdf", "application/pdf"),
        ("json", "application/json"),
        ("txt", "text/plain"),
        ("csv", "text/csv"),
        ("xml", "text/xml"),
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("gif", "image/gif"),
        ("webp", "image/webp"),
        ("epub", "application/epub+zip"),
    ];
    let mut out: Vec<String> = Vec::new();
    for p in filters.iter().flat_map(|f| f.patterns.iter()) {
        let ext = p.rfind('.').map_or("", |d| &p[d + 1..]).to_ascii_lowercase();
        let Some(&(_, m)) = MIME.iter().find(|(e, _)| *e == ext).filter(|_| !ext.is_empty() && ext != "*") else {
            return Vec::new(); // any file: an unknown type must not hide the one asked for
        };
        if !out.iter().any(|x| x == m) {
            out.push(m.to_string());
        }
    }
    out
}

fn outcome_of(r: PickResult) -> Outcome {
    let mut o = Outcome { ok: r.ok, path: r.path, error: if r.ok { String::new() } else { r.error }, paths: Vec::new() };
    if o.ok {
        o.paths = r.paths;
        if o.paths.is_empty() && !o.path.is_empty() {
            o.paths.push(o.path.clone());
        }
        if o.path.is_empty()
            && let Some(first) = o.paths.first()
        {
            o.path = first.clone();
        }
    }
    o
}

fn wait(cx: &mut Cx, me: ItemId, answered: Fire) -> u32 {
    let ticket = pick::next_ticket(cx);
    cx.file_dialogs.waiting.retain(|w| w.0 != me);
    cx.file_dialogs.waiting.push((me, ticket, answered));
    ticket
}

/// Opens the platform's dialog for control `me`. `save` asks where to write `source_file`
/// (copied there; Android cannot hand out a path to write to). `suggested_name` is
/// offered, given `default_suffix` by pick's rule. `multiple` lets an open pick several.
/// False when the platform has no dialog (the control then says rejected). `options` is
/// The dialog's option bits: 0x4 DontConfirmOverwrite is the one that changes anything.
#[allow(clippy::too_many_arguments)]
/// A control's `currentFolder` as a local path: "file:///C:/Users/me" is "C:/Users/me",
/// "file:///home/me" is "/home/me", its %XX read; a plain path is itself. A URL of
/// another scheme is nothing: the dialog opens where it would have.
pub fn local_path(path_or_url: &str) -> String {
    if !path_or_url.contains("://") {
        return path_or_url.to_string();
    }
    let Some(rest) = path_or_url.strip_prefix("file://") else { return String::new() };
    let b = rest.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = if b[i] == b'%' && i + 2 < b.len() { (b[i + 1] as char).to_digit(16).zip((b[i + 2] as char).to_digit(16)) } else { None };
        match hex {
            Some((hi, lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    // "/C:/Users": the drive, not a folder called "C:" at the root
    if out.len() >= 3 && out[0] == b'/' && out[1].is_ascii_alphabetic() && out[2] == b':' {
        out.remove(0);
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `current_folder` is where the dialog opens, a path or a file: URL ([`local_path`]), on
/// the platforms that can be told.
#[allow(clippy::too_many_arguments)]
pub fn open(cx: &mut Cx, me: ItemId, save: bool, title: &str, name_filters: &[String], suggested_name: &str, source_file: &str, answered: Fire, options: i32, default_suffix: &str, multiple: bool, current_folder: &str) -> bool {
    let ticket = wait(cx, me, answered);
    let filters = parse_filters(name_filters);
    // setDefaultSuffix drops a leading dot
    let suffix = default_suffix.trim_start_matches('.').to_string();
    let started = if save {
        let mimes = mime_types_for(&filters);
        let q = SaveRequest {
            title: title.to_string(),
            // Offered with its extension already (the first filter's, as the dialog starts
            // on it): Android's creator has no rule of its own.
            suggested_name: pick::with_default_suffix(suggested_name, &suffix, filters.first()),
            default_suffix: suffix.clone(),
            mime_type: mimes.first().cloned().unwrap_or_else(|| "application/octet-stream".to_string()),
            filters,
            source_path: source_file.to_string(),
            confirm_overwrite: options & 0x4 == 0,
            start_dir: local_path(current_folder),
        };
        pick::save_file_ticket(cx, &q, ticket)
    } else {
        let q = OpenRequest { title: title.to_string(), mime_types: mime_types_for(&filters), filters, dest_path: String::new(), multiple, start_dir: local_path(current_folder) };
        pick::open_file_ticket(cx, &q, ticket)
    };
    if !started {
        leave(cx, me);
    }
    started
}

/// The FolderDialog control's: the platform's folder picker for `me`. False when the
/// platform has none. `current_folder` as [`open`]'s; `accept_label` is the word on the
/// button that takes the folder, where the platform's dialog has one to set.
pub fn open_folder(cx: &mut Cx, me: ItemId, title: &str, answered: Fire, current_folder: &str, accept_label: &str) -> bool {
    let ticket = wait(cx, me, answered);
    let q = FolderRequest { title: title.to_string(), start_dir: local_path(current_folder), accept_label: accept_label.to_string(), ..FolderRequest::default() };
    let started = pick::pick_folder_ticket(cx, &q, ticket);
    if !started {
        leave(cx, me);
    }
    started
}

/// The control is going: an answer still to come is dropped.
pub fn leave(cx: &mut Cx, me: ItemId) {
    cx.file_dialogs.waiting.retain(|w| w.0 != me);
    cx.file_dialogs.outcomes.retain(|w| w.0 != me);
}

/// What the last answer to control `me` was: what its answer function reads.
pub fn outcome(cx: &Cx, me: ItemId) -> Outcome {
    cx.file_dialogs.outcomes.iter().find(|o| o.0 == me).map(|o| o.1.clone()).unwrap_or_default()
}

/// The answers the host gave since the last frame, each to the control still waiting for
/// it (pick::answer queues them; nav::frame_tasks runs this).
pub(crate) fn deliver(cx: &mut Cx, d: Dispatch<'_>) {
    for (ticket, r) in std::mem::take(&mut cx.picks.answers) {
        // the control went, or asked again since
        let Some(i) = cx.file_dialogs.waiting.iter().position(|w| w.1 == ticket) else { continue };
        let (me, _, answered) = cx.file_dialogs.waiting.remove(i);
        cx.file_dialogs.outcomes.retain(|o| o.0 != me);
        cx.file_dialogs.outcomes.push((me, outcome_of(r)));
        call(cx, &mut *d, Some(answered), Call::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_filters_read() {
        let f = parse_filters(&["Zip files (*.zip)".into(), "Images (*.png *.JPG)".into(), "All files (*)".into(), "*.txt;*.md".into(), "  ".into()]);
        assert_eq!(f.len(), 4);
        assert_eq!((f[0].label.as_str(), f[0].patterns.clone()), ("Zip files", vec!["*.zip".to_string()]));
        assert_eq!(f[2].patterns, vec!["*.*".to_string()]);
        assert_eq!((f[3].label.as_str(), f[3].patterns.len()), ("*.txt;*.md", 2));
        assert_eq!(mime_types_for(&f[..2]), vec!["application/zip", "image/png", "image/jpeg"]);
        assert!(mime_types_for(&f).is_empty());
    }

    // ---- DIL's tests/controls-pick/pick-test.cpp (filters, no hooks, answers, more
    // answers; its suffixes are pick.rs's). rdil has no camera picker yet: the
    // capture_photo checks have nothing to ask. ----

    use crate::input::Args;
    use crate::pick::PickHost;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// The fake hooks: remember the request and its ticket, answer when the test says.
    #[derive(Default)]
    struct Seen {
        open: Option<OpenRequest>,
        save: Option<SaveRequest>,
        folder: Option<FolderRequest>,
        ticket: u32,
    }

    struct Fake(Rc<RefCell<Seen>>);

    impl PickHost for Fake {
        fn open_file(&mut self, req: &OpenRequest, ticket: u32) -> bool {
            let mut s = self.0.borrow_mut();
            (s.open, s.ticket) = (Some(req.clone()), ticket);
            true
        }
        fn save_file(&mut self, req: &SaveRequest, ticket: u32) -> bool {
            let mut s = self.0.borrow_mut();
            (s.save, s.ticket) = (Some(req.clone()), ticket);
            true
        }
        fn pick_folder(&mut self, req: &FolderRequest, ticket: u32) -> bool {
            let mut s = self.0.borrow_mut();
            (s.folder, s.ticket) = (Some(req.clone()), ticket);
            true
        }
    }

    fn with_fake() -> (Cx, Rc<RefCell<Seen>>) {
        let mut cx = Cx::manual();
        let seen = Rc::new(RefCell::new(Seen::default()));
        pick::set_host(&mut cx, Some(Box::new(Fake(seen.clone()))));
        (cx, seen)
    }

    /// A pretend control: an item, and the Fire its answer function is.
    fn control(cx: &mut Cx, n: u32) -> (ItemId, Fire) {
        (cx.tree.create(crate::item::Kind::Item(Default::default())), Fire { owner: n, index: crate::call::CALL_BASE })
    }

    /// The host answers `ticket`; the next frame's delivery: which controls heard.
    fn answer(cx: &mut Cx, ticket: u32, r: PickResult) -> Vec<u32> {
        pick::answer(cx, ticket, r);
        let mut heard = Vec::new();
        deliver(cx, &mut |_cx, fr, args| {
            if let Args::Call(_) = args {
                heard.push(fr.owner);
            }
        });
        heard
    }

    fn ok(path: &str) -> PickResult {
        PickResult { ok: true, path: path.to_string(), ..PickResult::default() }
    }

    #[test]
    fn pick_test_filters() {
        let f = parse_filters(&strings(&["Zip files (*.zip)", "Images (*.png *.jpg)", "All files (*)"]));
        assert_eq!(f.len(), 3, "three filters");
        assert!(f[0].label == "Zip files" && f[0].patterns == strings(&["*.zip"]), "label and pattern");
        assert_eq!(f[1].patterns, strings(&["*.png", "*.jpg"]), "two patterns");
        assert_eq!(f[2].patterns, strings(&["*.*"]), "* is every file");
        let bare = parse_filters(&strings(&["*.db", "", "  (*.hex)"]));
        assert_eq!(bare.len(), 2, "a bare pattern list counts, an empty one does not");
        assert!(bare[0].label == "*.db" && bare[0].patterns == strings(&["*.db"]), "bare list");
        assert_eq!(bare[1].patterns, strings(&["*.hex"]), "no label");
        assert_eq!(mime_types_for(&parse_filters(&strings(&["Zip (*.zip)"]))), strings(&["application/zip"]), "zip's type");
        assert_eq!(mime_types_for(&parse_filters(&strings(&["Pictures (*.png *.JPG *.jpeg)"]))), strings(&["image/png", "image/jpeg"]), "image types, once each, any case");
        assert!(mime_types_for(&parse_filters(&strings(&["Zip (*.zip)", "All (*)"]))).is_empty(), "any file among them: anything");
        assert!(mime_types_for(&parse_filters(&strings(&["Firmware (*.hex)"]))).is_empty(), "an unknown extension: anything, rather than hiding it");
    }

    #[test]
    fn pick_test_no_hooks() {
        let mut cx = Cx::manual();
        assert!(!pick::can_pick(&cx), "no host, nothing on offer");
        let (c, f) = control(&mut cx, 1);
        assert!(!open(&mut cx, c, false, "", &[], "", "", f, 0, "", false, ""), "the dialog says it could not open");
        assert!(cx.file_dialogs.waiting.is_empty(), "no answer without a dialog");
    }

    #[test]
    fn pick_test_answers() {
        let (mut cx, seen) = with_fake();
        assert!(pick::can_pick(&cx), "the desktop's set: open and save");
        let (c, f) = control(&mut cx, 1);
        assert!(open(&mut cx, c, false, "Pick", &strings(&["Zip files (*.zip)"]), "", "", f, 0, "", false, ""), "open starts");
        {
            let s = seen.borrow();
            let q = s.open.as_ref().expect("an open request");
            assert!(q.title == "Pick" && q.filters.len() == 1 && q.mime_types.len() == 1 && q.dest_path.is_empty(), "the request as asked");
        }
        let t = seen.borrow().ticket;
        assert_eq!(answer(&mut cx, t, ok("/tmp/a.zip")), [1], "the answer reaches the control");
        assert_eq!(outcome(&cx, c), Outcome { ok: true, path: "/tmp/a.zip".into(), paths: strings(&["/tmp/a.zip"]), error: String::new() });
        assert!(answer(&mut cx, t, ok("/tmp/again.zip")).is_empty(), "one answer per request");

        assert!(open(&mut cx, c, true, "", &strings(&["Text (*.txt)"]), "notes.txt", "/src/notes.txt", f, 0, "", false, ""), "save starts");
        {
            let s = seen.borrow();
            let q = s.save.as_ref().expect("a save request");
            assert!(q.suggested_name == "notes.txt" && q.source_path == "/src/notes.txt" && q.mime_type == "text/plain", "the save request");
        }
        let t = seen.borrow().ticket;
        assert_eq!(answer(&mut cx, t, PickResult::default()), [1], "a cancel reaches it too");
        assert!(!outcome(&cx, c).ok);

        // A control that goes before its answer hears nothing.
        let (gone, gf) = control(&mut cx, 2);
        open(&mut cx, gone, false, "", &[], "", "", gf, 0, "", false, "");
        let t = seen.borrow().ticket;
        leave(&mut cx, gone);
        assert!(answer(&mut cx, t, ok("/tmp/late")).is_empty(), "left: the late answer is dropped");

        // Asking again: the first request's answer is stale.
        let (twice, tf) = control(&mut cx, 3);
        open(&mut cx, twice, false, "", &[], "", "", tf, 0, "", false, "");
        let first = seen.borrow().ticket;
        open(&mut cx, twice, false, "", &[], "", "", tf, 0, "", false, "");
        let second = seen.borrow().ticket;
        assert!(answer(&mut cx, first, ok("/first")).is_empty(), "the superseded answer is dropped");
        assert_eq!(answer(&mut cx, second, ok("/second")), [3]);
        assert_eq!(outcome(&cx, twice).path, "/second", "the latest one is heard");
    }

    #[test]
    fn pick_test_more_answers() {
        let (mut cx, seen) = with_fake();
        let (c, f) = control(&mut cx, 1);
        open(&mut cx, c, true, "", &strings(&["Deck backup (*.adbk)", "All files (*)"]), "deck-2026", "", f, 0, ".adbk", false, "");
        {
            let s = seen.borrow();
            let q = s.save.as_ref().expect("a save request");
            assert_eq!(q.default_suffix, "adbk", "the suffix reaches the dialog without its dot");
            assert_eq!(q.suggested_name, "deck-2026.adbk", "the suggestion is given it");
            assert!(q.source_path.is_empty(), "no source: nothing to copy");
        }
        open(&mut cx, c, true, "", &strings(&["Text (*.txt)"]), "notes", "/src", f, 0, "", false, "");
        {
            let s = seen.borrow();
            let q = s.save.as_ref().expect("a save request");
            assert!(q.suggested_name == "notes" && q.default_suffix.is_empty(), "no suffix: as given");
        }
        let t = seen.borrow().ticket;
        answer(&mut cx, t, PickResult { error: "cannot write X".into(), ..PickResult::default() });
        let o = outcome(&cx, c);
        assert!(!o.ok && o.error == "cannot write X", "the error reaches the control");
        open(&mut cx, c, true, "", &[], "n", "/src", f, 0, "", false, "");
        let t = seen.borrow().ticket;
        answer(&mut cx, t, PickResult::default());
        assert!(outcome(&cx, c).error.is_empty(), "a cancel has none");

        open(&mut cx, c, false, "", &[], "", "", f, 0, "", true, "");
        assert!(seen.borrow().open.as_ref().is_some_and(|q| q.multiple), "OpenFiles asks for several");
        let t = seen.borrow().ticket;
        answer(&mut cx, t, PickResult { ok: true, paths: strings(&["/a", "/b", "/c"]), ..PickResult::default() });
        let o = outcome(&cx, c);
        assert!(o.ok && o.path == "/a" && o.paths.len() == 3, "every file, the first as path");

        open(&mut cx, c, false, "", &[], "", "", f, 0, "", false, "");
        assert!(seen.borrow().open.as_ref().is_some_and(|q| !q.multiple), "OpenFile asks for one");
        let t = seen.borrow().ticket;
        answer(&mut cx, t, ok("/one"));
        assert_eq!(outcome(&cx, c).paths, strings(&["/one"]), "one file: paths holds it");
    }

    /// currentFolder and acceptLabel reach the platform's request (controls review
    /// 2026-12-25e: they were taken and dropped). DIL's pick-test, where_it_opens.
    #[test]
    fn pick_test_where_it_opens() {
        assert!(local_path("C:/Users/me") == "C:/Users/me" && local_path("/home/me") == "/home/me", "a path is itself");
        assert_eq!(local_path("file:///C:/Users/me"), "C:/Users/me", "a file: URL with a drive");
        assert_eq!(local_path("file:///home/me/My%20Files"), "/home/me/My Files", "a file: URL, its %XX read");
        assert!(local_path("content://tree/primary").is_empty() && local_path("").is_empty(), "another scheme: nothing");

        let (mut cx, seen) = with_fake();
        let (c, f) = control(&mut cx, 1);
        open(&mut cx, c, false, "", &[], "", "", f, 0, "", false, "file:///home/me");
        assert_eq!(seen.borrow().open.as_ref().map(|q| q.start_dir.clone()), Some("/home/me".to_string()), "an open starts in currentFolder");
        open(&mut cx, c, true, "", &[], "a.txt", "", f, 0, "", false, "/srv/out");
        assert_eq!(seen.borrow().save.as_ref().map(|q| q.start_dir.clone()), Some("/srv/out".to_string()), "a save too");
        open(&mut cx, c, false, "", &[], "", "", f, 0, "", false, "");
        assert!(seen.borrow().open.as_ref().is_some_and(|q| q.start_dir.is_empty()), "none asked: none sent");

        assert!(open_folder(&mut cx, c, "Export to", f, "file:///C:/out", "Export here"), "a folder starts");
        let q = seen.borrow().folder.clone().expect("the folder request");
        assert!(q.title == "Export to" && q.start_dir == "C:/out" && q.accept_label == "Export here", "where, and the button's word");
        let t = seen.borrow().ticket;
        assert_eq!(answer(&mut cx, t, ok("C:/out/2026")), vec![1], "its answer reaches the control");
        assert_eq!(outcome(&cx, c).path, "C:/out/2026");
    }
}
