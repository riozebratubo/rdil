#!/usr/bin/env python3
"""The by-hand part of carrying DIL's 2026-12-26 fixes (after carry.py): what was left of
the controls review of 2026-12-25e.

carry.py brought the styles' split grips, frame rims and cupertino's placeholder, the
TabBar's sideways wheel and the dialogs' comments. Here:

  - its two conflicts, FileDialog's and FolderDialog's native opens, in Rust;
  - `currentFolder` and FolderDialog's `acceptLabel` through the runtime to the
    platforms' dialogs: Windows (the shell's), Linux (the portal's current_folder and
    accept_label), macOS (the panels' directoryURL and prompt);
  - the guides' rows that said the two were ignored, in DIL's docs and here.

    python tools/controls-dev/carry_1226.py

Run once.
"""
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
DIL = os.path.normpath(os.path.join(ROOT, "..", "dil"))
bad = 0


def sub(path, old, new, count=1):
    global bad
    p = path if os.path.isabs(path) else os.path.join(ROOT, path.replace("/", os.sep))
    raw = open(p, "rb").read()
    crlf = b"\r\n" in raw
    t = raw.decode("utf-8").replace("\r\n", "\n")
    if t.count(old) != count:
        bad += 1
        print("MISS (%d) %s: %s" % (t.count(old), path, old.strip().splitlines()[0][:80]))
        return
    t = t.replace(old, new)
    if crlf:
        t = t.replace("\n", "\r\n")
    open(p, "wb").write(t.encode("utf-8"))


def resub(path, pattern, repl, least):
    """A regular expression's replacement on every line it matches; `least` is how many
    it must be."""
    global bad
    p = os.path.join(ROOT, path.replace("/", os.sep))
    raw = open(p, "rb").read()
    crlf = b"\r\n" in raw
    t, n = re.subn(pattern, repl, raw.decode("utf-8").replace("\r\n", "\n"))
    if n < least:
        bad += 1
        print("MISS (%d of %d) %s: %s" % (n, least, path, pattern[:60]))
        return
    if crlf:
        t = t.replace("\n", "\r\n")
    open(p, "wb").write(t.encode("utf-8"))


CONFLICT = re.compile(r"<<<<<<< rdil\n(.*?)=======\n(.*?)>>>>>>> dil-now\n", re.S)


def ours(path):
    """A conflict whose two sides are the same call in Rust and in C++: rdil's kept."""
    global bad
    p = os.path.join(ROOT, path.replace("/", os.sep))
    raw = open(p, "rb").read()
    crlf = b"\r\n" in raw
    t, n = CONFLICT.subn(lambda m: m.group(1), raw.decode("utf-8").replace("\r\n", "\n"))
    if n != 1:
        bad += 1
        print("MISS %s: %d conflicts, 1 looked for" % (path, n))
        return
    if crlf:
        t = t.replace("\n", "\r\n")
    open(p, "wb").write(t.encode("utf-8"))


# ---- the two controls ---------------------------------------------------------------
F = "controls/common/file_dialog.dil"
ours(F)
sub(F, """        let (options, suffix) = (self.options(), self.default_suffix().to_string());
        return rdil_ui::file_dialog::open(self.cx(), me, save, &title, &filters, &name, &source, answered, options, &suffix, many);
""", """        let (options, suffix, folder) = (self.options(), self.default_suffix().to_string(), self.current_folder().to_string());
        return rdil_ui::file_dialog::open(self.cx(), me, save, &title, &filters, &name, &source, answered, options, &suffix, many, &folder);
""")
D = "controls/common/folder_dialog.dil"
ours(D)
sub(D, """        let title = self.title().to_string();
        return rdil_ui::file_dialog::open_folder(self.cx(), me, &title, answered);
""", """        let (title, folder, accept) = (self.title().to_string(), self.current_folder().to_string(), self.accept_label().to_string());
        return rdil_ui::file_dialog::open_folder(self.cx(), me, &title, answered, &folder, &accept);
""")
# (rdil's Mac has a folder picker, which DIL's has not)
sub(D, "// on the button that takes the folder, on Windows and Linux; Android's picker\n",
    "// on the button that takes the folder, on Windows, Linux and macOS; Android's picker\n")

# ---- the requests -------------------------------------------------------------------
P = "crates/rdil-ui/src/pick.rs"
sub(P, """    /// more than one may be picked (ExistingFiles)
    pub multiple: bool,
}
""", """    /// more than one may be picked (ExistingFiles)
    pub multiple: bool,
    /// The folder the dialog opens in (a local path), where the platform's dialog can be
    /// told: Windows, Linux, macOS. Empty: where it last was.
    pub start_dir: String,
}
""")
sub(P, """    /// defaultSuffix, without its dot
    pub default_suffix: String,
}
""", """    /// defaultSuffix, without its dot
    pub default_suffix: String,
    /// The folder the dialog opens in, as OpenRequest's. A suggested_name that is a
    /// whole path opens in its own folder instead.
    pub start_dir: String,
}
""")
sub(P, """    /// Android: entries with these names, at any depth, are not copied
    pub skip_names: Vec<String>,
}
""", """    /// Android: entries with these names, at any depth, are not copied
    pub skip_names: Vec<String>,
    /// The folder the dialog opens in, as OpenRequest's.
    pub start_dir: String,
    /// The word on the button that takes the folder, where the dialog has one to set
    /// (Windows, Linux, macOS). Empty: the platform's own.
    pub accept_label: String,
}
""")

# ---- the controls' glue -------------------------------------------------------------
G = "crates/rdil-ui/src/file_dialog.rs"
sub(G, """pub fn open(cx: &mut Cx, me: ItemId, save: bool, title: &str, name_filters: &[String], suggested_name: &str, source_file: &str, answered: Fire, options: i32, default_suffix: &str, multiple: bool) -> bool {
""", """/// A control's `currentFolder` as a local path: "file:///C:/Users/me" is "C:/Users/me",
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
""")
sub(G, """            confirm_overwrite: options & 0x4 == 0,
        };
""", """            confirm_overwrite: options & 0x4 == 0,
            start_dir: local_path(current_folder),
        };
""")
sub(G, """        let q = OpenRequest { title: title.to_string(), mime_types: mime_types_for(&filters), filters, dest_path: String::new(), multiple };
""", """        let q = OpenRequest { title: title.to_string(), mime_types: mime_types_for(&filters), filters, dest_path: String::new(), multiple, start_dir: local_path(current_folder) };
""")
sub(G, """/// platform has none.
pub fn open_folder(cx: &mut Cx, me: ItemId, title: &str, answered: Fire) -> bool {
    let ticket = wait(cx, me, answered);
    let q = FolderRequest { title: title.to_string(), ..FolderRequest::default() };
""", """/// platform has none. `current_folder` as [`open`]'s; `accept_label` is the word on the
/// button that takes the folder, where the platform's dialog has one to set.
pub fn open_folder(cx: &mut Cx, me: ItemId, title: &str, answered: Fire, current_folder: &str, accept_label: &str) -> bool {
    let ticket = wait(cx, me, answered);
    let q = FolderRequest { title: title.to_string(), start_dir: local_path(current_folder), accept_label: accept_label.to_string(), ..FolderRequest::default() };
""")
# its tests: the calls, the fake's folder picker, and what is new
resub(G, r'(open\(&mut cx, [^\n]*?, 0, "[^"\n]*", (?:false|true))\)', r'\1, "")', 11)
sub(G, """        save: Option<SaveRequest>,
        ticket: u32,
    }
""", """        save: Option<SaveRequest>,
        folder: Option<FolderRequest>,
        ticket: u32,
    }
""")
sub(G, """        fn pick_folder(&mut self, _req: &FolderRequest, _ticket: u32) -> bool {
            false
        }
    }

    fn with_fake()""", """        fn pick_folder(&mut self, req: &FolderRequest, ticket: u32) -> bool {
            let mut s = self.0.borrow_mut();
            (s.folder, s.ticket) = (Some(req.clone()), ticket);
            true
        }
    }

    fn with_fake()""")
sub(G, """        assert_eq!(outcome(&cx, c).paths, strings(&["/one"]), "one file: paths holds it");
    }
}
""", """        assert_eq!(outcome(&cx, c).paths, strings(&["/one"]), "one file: paths holds it");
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
""")

# ---- Windows ------------------------------------------------------------------------
S = "crates/rdil-sys/src/shell.rs"
sub(S, "const SLOT_SET_TITLE: usize = 17;\n", "const SLOT_SET_TITLE: usize = 17;\nconst SLOT_SET_OK_BUTTON_LABEL: usize = 18;\n")
sub(S, """pub fn open_file(owner: Hwnd, title: &str, filters: &[Filter], multiple: bool) -> Picked {
""", """/// `start`: the folder it opens in (backslashes); "" where it last was.
pub fn open_file(owner: Hwnd, title: &str, filters: &[Filter], multiple: bool, start: &str) -> Picked {
""")
sub(S, """    let t = wide(title);
    let mut o = OpenFileNameW {
""", """    let t = wide(title);
    let dir = wide(start);
    let mut o = OpenFileNameW {
""")
sub(S, """        initial_dir: null(),
        title: if title.is_empty() { null() } else { t.as_ptr() },
""", """        initial_dir: if start.is_empty() { null() } else { dir.as_ptr() },
        title: if title.is_empty() { null() } else { t.as_ptr() },
""")
sub(S, """pub fn save_file(owner: Hwnd, title: &str, filters: &[Filter], default_suffix: &str, suggested: &str, confirm_overwrite: bool) -> Picked {
""", """/// `start`: the folder it opens in, unless `suggested` names one of its own.
pub fn save_file(owner: Hwnd, title: &str, filters: &[Filter], default_suffix: &str, suggested: &str, confirm_overwrite: bool, start: &str) -> Picked {
""")
sub(S, """    set_title(&d, title);
    // a suggestion that is a whole path opens in its folder, with its name in the box
""", """    set_title(&d, title);
    set_folder(&d, start);
    // a suggestion that is a whole path opens in its folder, with its name in the box
""")
sub(S, """pub fn pick_folder(owner: Hwnd, title: &str) -> Picked {
""", """/// `start`: the folder it opens in. `accept`: the word on the button that takes the
/// folder; "" the shell's own.
pub fn pick_folder(owner: Hwnd, title: &str, start: &str, accept: &str) -> Picked {
""")
sub(S, """    add_options(&d, FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR, 0);
    set_title(&d, title);
    match show_and_take(&d, owner, "folder") {
""", """    add_options(&d, FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR, 0);
    set_title(&d, title);
    set_folder(&d, start);
    if !accept.is_empty() {
        let a = wide(accept);
        // SAFETY: IFileDialog::SetOkButtonLabel with a NUL-terminated string.
        unsafe { slot::<unsafe extern "system" fn(Obj, *const u16) -> Hresult>(d.0, SLOT_SET_OK_BUTTON_LABEL)(d.0, a.as_ptr()) };
    }
    match show_and_take(&d, owner, "folder") {
""")
W = "crates/rdil-host-windows/src/pick.rs"
sub(W, """        let got = shell::open_file(win::active_window(), &q.title, &filters(&q.filters), q.multiple);
""", """        let got = shell::open_file(win::active_window(), &q.title, &filters(&q.filters), q.multiple, &q.start_dir.replace('/', "\\\\"));
""")
sub(W, """        let got = shell::save_file(win::active_window(), &q.title, &filters(&q.filters), &q.default_suffix, &q.suggested_name, q.confirm_overwrite);
""", """        let got = shell::save_file(win::active_window(), &q.title, &filters(&q.filters), &q.default_suffix, &q.suggested_name, q.confirm_overwrite, &q.start_dir.replace('/', "\\\\"));
""")
sub(W, """        let got = shell::pick_folder(win::active_window(), &q.title);
""", """        let got = shell::pick_folder(win::active_window(), &q.title, &q.start_dir.replace('/', "\\\\"), &q.accept_label);
""")

# ---- Linux: the portal --------------------------------------------------------------
L = "crates/rdil-host-linux/src/portal.rs"
sub(L, """    pub fn open_file(&mut self, q: &OpenRequest, ticket: u32) -> bool {
        let mut o = vec![("multiple", Value::Bool(q.multiple))];
        if !q.filters.is_empty() {
            o.push(("filters", filters(&q.filters)));
        }
""", """    pub fn open_file(&mut self, q: &OpenRequest, ticket: u32) -> bool {
        let mut o = vec![("multiple", Value::Bool(q.multiple))];
        if !q.filters.is_empty() {
            o.push(("filters", filters(&q.filters)));
        }
        if let Some(at) = current_folder(&q.start_dir) {
            o.push(("current_folder", at));
        }
""")
sub(L, """        if !q.filters.is_empty() {
            o.push(("filters", filters(&q.filters)));
        }
        let title = if q.title.is_empty() { "Save" } else { &q.title };
""", """        if !q.filters.is_empty() {
            o.push(("filters", filters(&q.filters)));
        }
        if let Some(at) = current_folder(&q.start_dir) {
            o.push(("current_folder", at));
        }
        let title = if q.title.is_empty() { "Save" } else { &q.title };
""")
sub(L, """        let o = vec![("multiple", Value::Bool(false)), ("directory", Value::Bool(true))];
""", """        let mut o = vec![("multiple", Value::Bool(false)), ("directory", Value::Bool(true))];
        if let Some(at) = current_folder(&q.start_dir) {
            o.push(("current_folder", at));
        }
        if !q.accept_label.is_empty() {
            o.push(("accept_label", Value::Str(q.accept_label.clone())));
        }
""")
sub(L, """/// The portals' filter list, a(sa(us)).
""", """/// The FileChooser's current_folder, ay: the path as bytes, its NUL with it. None for no
/// folder asked.
fn current_folder(start_dir: &str) -> Option<Value> {
    if start_dir.is_empty() {
        return None;
    }
    let mut bytes = start_dir.as_bytes().to_vec();
    bytes.push(0);
    Some(Value::Bytes(bytes))
}

/// The portals' filter list, a(sa(us)).
""")

# ---- macOS --------------------------------------------------------------------------
M = "crates/rdil-sys/src/macos/panels.rs"
sub(M, """    /// a save panel's suggested name
    pub name: String,
}
""", """    /// a save panel's suggested name
    pub name: String,
    /// the folder it opens in; empty: where it last was
    pub folder: String,
    /// the word on the button that takes the choice; empty: the panel's own
    pub accept: String,
}

/// Where a panel opens and what its button says, as the spec asks.
fn place(p: Id, spec: &PanelSpec) {
    if !spec.folder.is_empty() {
        let u: Id = msg!(Id; objc::class(c"NSURL"), "fileURLWithPath:isDirectory:", objc::ns_string(&spec.folder) => Id, objc::YES => Bool);
        if !u.is_null() {
            msg!((); p, "setDirectoryURL:", u => Id);
        }
    }
    if !spec.accept.is_empty() {
        msg!((); p, "setPrompt:", objc::ns_string(&spec.accept) => Id);
    }
}
""")
sub(M, """    if !folders && !spec.extensions.is_empty() && !spec.extensions.iter().any(|e| e == "*") {
        msg!((); p, "setAllowedContentTypes:", content_types(&spec.extensions) => Id);
    }
    begin(p, ticket, false, over)
""", """    if !folders && !spec.extensions.is_empty() && !spec.extensions.iter().any(|e| e == "*") {
        msg!((); p, "setAllowedContentTypes:", content_types(&spec.extensions) => Id);
    }
    place(p, spec);
    begin(p, ticket, false, over)
""")
sub(M, """    if !spec.extensions.is_empty() && !spec.extensions.iter().any(|e| e == "*") {
        msg!((); p, "setAllowedContentTypes:", content_types(&spec.extensions) => Id);
    }
    begin(p, ticket, true, over)
""", """    if !spec.extensions.is_empty() && !spec.extensions.iter().any(|e| e == "*") {
        msg!((); p, "setAllowedContentTypes:", content_types(&spec.extensions) => Id);
    }
    place(p, spec);
    begin(p, ticket, true, over)
""")
MH = "crates/rdil-host-macos/src/pick.rs"
sub(MH, """        let spec = PanelSpec { title: q.title.clone(), extensions: extensions(&q.filters), multiple: q.multiple, name: String::new() };
""", """        let spec = PanelSpec { title: q.title.clone(), extensions: extensions(&q.filters), multiple: q.multiple, folder: q.start_dir.clone(), ..PanelSpec::default() };
""")
sub(MH, """        let spec = PanelSpec { title: q.title.clone(), extensions: extensions(&q.filters), multiple: false, name: q.suggested_name.clone() };
""", """        let spec = PanelSpec { title: q.title.clone(), extensions: extensions(&q.filters), multiple: false, name: q.suggested_name.clone(), folder: q.start_dir.clone(), ..PanelSpec::default() };
""")
sub(MH, """        let spec = PanelSpec { title: q.title.clone(), ..PanelSpec::default() };
""", """        let spec = PanelSpec { title: q.title.clone(), folder: q.start_dir.clone(), accept: q.accept_label.clone(), ..PanelSpec::default() };
""")

# ---- the guides ---------------------------------------------------------------------
for doc, mac in ((os.path.join(DIL, "docs", "dil_controls", "09-popups-dialogs-menus.md"), False),
                 ("docs/controls/09-popups-dialogs-menus.md", True)):
    sub(doc, "| `currentFolder` | accepted and ignored |\n",
        "| `currentFolder` | where the dialog opens, a path or a `file:` URL, on Windows, Linux and macOS (a suggested "
        "`selectedFile` that is a whole path opens in its own folder instead); Android's picker starts where the system says |\n")
    sub(doc, "| `currentFolder`, `options`, `acceptLabel`, `rejectLabel` | accepted and ignored: the platform's picker has its own |\n",
        "| `currentFolder` | where the picker opens, a path or a `file:` URL, on %s; Android's starts where the system says |\n"
        "| `acceptLabel` | the word on the button that takes the folder, on %s |\n"
        "| `options`, `rejectLabel` | accepted and ignored: no platform's picker has a place for them |\n"
        % (("Windows, Linux and macOS", "Windows, Linux and macOS") if mac else ("Windows and Linux", "Windows and Linux")))

if bad:
    print("%d miss(es)" % bad)
sys.exit(1 if bad else 0)
