//! Drags from other apps onto a window, and out of the app to them (DIL's
//! dil_drop_win32.cpp). Explorer's files arrive as CF_HDROP, text as CF_UNICODETEXT; an
//! Automatic drag's DragOut becomes a data object -- text/plain as CF_UNICODETEXT,
//! text/html as CF_HTML, file URLs as CF_HDROP (with "Preferred DropEffect" saying copy),
//! other URLs as UniformResourceLocator(W), image/png as "PNG" and any other MIME type as a
//! format registered under its name -- handed to DoDragDrop from the main window's
//! procedure, with the host not borrowed (OLE's loop is modal and calls back in).

use rdil_sys::dragdrop::{self as dd, DataView, DropHandler};
use rdil_sys::win::{self as w, Hwnd, Point};
use rdil_ui::Vec2;
use rdil_ui::drop::DragOut;
use rdil_ui::item::Tree;
use rdil_ui::window::WindowId;
use std::cell::{Cell, RefCell};

const MOVE_ACTION: i32 = 2;

thread_local! {
    /// the data object of our drag that is out, while it is
    static LIVE: Cell<usize> = const { Cell::new(0) };
    /// the drag the runtime handed over, waiting for the main window to run it
    static WAITING: RefCell<Option<DragOut>> = const { RefCell::new(None) };
    static MAIN: Cell<Hwnd> = const { Cell::new(Hwnd::NULL) };
    /// an app's own drop targets, in place of the host's (set_drop_target_maker)
    static MAKER: Cell<Option<DropTargetMaker>> = const { Cell::new(None) };
    /// an app's own drag, waiting for the main window to run it (run_modal_drag)
    static MODAL: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// Makes a window's drop target: its window, and the Window element it shows (None for the
/// app's own).
pub type DropTargetMaker = fn(Hwnd, Option<WindowId>) -> Box<dyn DropHandler>;

/// An app's own drop targets for every window opened from now on, in place of the host's
/// (DIL's set_drop_target_maker): an app hands drags to the shell's targets. None: the host's.
pub fn set_drop_target_maker(make: Option<DropTargetMaker>) {
    MAKER.with(|m| m.set(make));
}

/// An app's own drag, run from the main window's procedure at its next turn -- the host not
/// borrowed, frames going on by the timer, as the host's drags out (DIL's run_modal_drag).
/// False when there is no main window to run it.
pub fn run_modal_drag(run: Box<dyn FnOnce()>) -> bool {
    let main = MAIN.with(Cell::get);
    if main.is_null() || !w::is_window(main) {
        return false;
    }
    MODAL.with(|m| *m.borrow_mut() = Some(run));
    w::post_message(main, drag_out_message(), 0, 0)
}

/// The app's waiting drag, taken.
pub fn take_modal() -> Option<Box<dyn FnOnce()>> {
    MODAL.with(|m| m.borrow_mut().take())
}

/// The message the main window runs a drag out on.
pub fn drag_out_message() -> u32 {
    thread_local! {
        static M: u32 = w::register_window_message("dil.drag-out");
    }
    M.with(|m| *m)
}

struct Target {
    hwnd: Hwnd,
    /// the Window element's the window shows; None for the app's own
    window: Option<WindowId>,
    usable: bool,
    ours: bool,
    allowed: u32,
}

/// MK_* as modifiers.
fn modifiers_of(keys: u32) -> i32 {
    (if keys & dd::MK_CONTROL != 0 { 0x0400_0000 } else { 0 }) | (if keys & dd::MK_SHIFT != 0 { 0x0200_0000 } else { 0 }) | (if keys & dd::MK_ALT != 0 { 0x0800_0000 } else { 0 })
}

impl Target {
    /// The window's client pixels are the frame's px.
    fn at(&self, pt: Point) -> Vec2 {
        let p = w::screen_to_client(self.hwnd, pt);
        Vec2::new(p.x as f32, p.y as f32)
    }

    /// A drop action as the effect told to the program the drag came from. Another
    /// program's files "moved" here are told as copied: the drop lands at our next frame,
    /// after DoDragDrop has returned, and a source told MOVE deletes its files then. Our own
    /// drag is told what was done.
    fn effect_of(&self, action: i32) -> u32 {
        if action == MOVE_ACTION && !self.ours {
            return dd::DROPEFFECT_COPY;
        }
        action as u32 & (dd::DROPEFFECT_COPY | dd::DROPEFFECT_MOVE | dd::DROPEFFECT_LINK)
    }

    fn with_tree<R>(&self, f: impl FnOnce(&mut Tree, Option<rdil_ui::ItemId>) -> R) -> Option<R> {
        let window = self.window;
        crate::app::with_host(|l| {
            let root = window.and_then(|id| rdil_ui::window::state(&l.cx, id)).and_then(|s| s.root);
            let r = f(&mut l.cx.tree, root);
            l.sched.dirty = true;
            r
        })
    }

    fn verdict(&self, pt: Point) -> u32 {
        if !self.usable {
            return dd::DROPEFFECT_NONE;
        }
        let at = self.at(pt);
        self.with_tree(|t, _| if t.external_drag_over(at) { t.external_drag_action() } else { 0 }).map_or(dd::DROPEFFECT_NONE, |a| if a == 0 { dd::DROPEFFECT_NONE } else { self.effect_of(a) })
    }

    fn tell_listener(&self, over: bool) {
        let h = self.hwnd;
        crate::app::with_host(|l| {
            crate::appbar::external_drag(&mut l.natives, &mut l.cx, h, over);
        });
    }
}

impl DropHandler for Target {
    fn enter(&mut self, data: &DataView, keys: u32, pt: Point, allowed: u32) -> u32 {
        self.ours = LIVE.with(Cell::get) != 0 && data.is(LIVE.with(Cell::get));
        self.usable = self.ours || data.offers_files() || data.offers_text();
        self.allowed = allowed & (dd::DROPEFFECT_COPY | dd::DROPEFFECT_MOVE | dd::DROPEFFECT_LINK);
        self.tell_listener(true);
        if self.usable {
            let (at, allowed) = (self.at(pt), self.allowed as i32);
            self.with_tree(|t, root| {
                t.external_drag_in(root);
                t.external_drag_actions(allowed, modifiers_of(keys));
                t.external_drag_enter(at);
            });
        }
        self.verdict(pt)
    }

    fn over(&mut self, keys: u32, pt: Point) -> u32 {
        if self.usable {
            let (at, allowed) = (self.at(pt), self.allowed as i32);
            self.with_tree(|t, root| {
                t.external_drag_in(root);
                t.external_drag_actions(allowed, modifiers_of(keys));
                t.external_drag_move(at);
            });
        }
        self.verdict(pt)
    }

    fn leave(&mut self) {
        self.tell_listener(false);
        if self.usable {
            self.with_tree(|t, _| t.external_drag_leave());
        }
        self.usable = false;
    }

    fn dropped(&mut self, data: &DataView, keys: u32, pt: Point) -> u32 {
        self.tell_listener(false);
        if !self.usable {
            return dd::DROPEFFECT_NONE;
        }
        self.usable = false;
        let files = data.files();
        let text = if files.is_empty() { data.text() } else { String::new() };
        let (at, allowed) = (self.at(pt), self.allowed as i32);
        let took = self.with_tree(|t, root| {
            t.external_drag_in(root);
            t.external_drag_actions(allowed, modifiers_of(keys));
            if t.external_drag_drop(at, &files, &text) { Some(t.external_drag_action()) } else { None }
        });
        match took.flatten() {
            Some(a) => self.effect_of(a),
            None => dd::DROPEFFECT_NONE,
        }
    }
}

/// OLE on this thread, then the window's drop target. `window` is the Window element's the
/// window shows; None for the app's own, whose installing also makes this the host that
/// carries Automatic drags out.
pub fn install(tree: &mut Tree, h: Hwnd, window: Option<WindowId>) -> bool {
    if !rdil_sys::com::ole_initialize() {
        rdil_core::log::warning("rdil", "drop: OleInitialize failed: no drops from other apps");
        return false;
    }
    let target: Box<dyn DropHandler> = match MAKER.with(Cell::get) {
        Some(make) => make(h, window),
        None => Box::new(Target { hwnd: h, window, usable: false, ours: false, allowed: dd::DROPEFFECT_COPY }),
    };
    if !dd::register_target(h, target) {
        rdil_core::log::warning("rdil", "drop: RegisterDragDrop failed");
        return false;
    }
    if window.is_none() && MAIN.with(Cell::get).is_null() {
        MAIN.with(|m| m.set(h));
        tree.set_drag_out_host(Some(post_drag_out));
    }
    true
}

pub fn remove(tree: &mut Tree, h: Hwnd) {
    dd::revoke_target(h);
    if MAIN.with(Cell::get) == h {
        MAIN.with(|m| m.set(Hwnd::NULL));
        tree.set_drag_out_host(None);
    }
}

/// The runtime's Automatic drag: run from the main window's procedure, on its message.
fn post_drag_out(_t: &mut Tree, out: &DragOut) -> bool {
    let main = MAIN.with(Cell::get);
    if main.is_null() || !w::is_window(main) {
        return false;
    }
    WAITING.with(|wt| *wt.borrow_mut() = Some(out.clone()));
    w::post_message(main, drag_out_message(), 0, 0)
}

/// The UTF-16 of `s` with its NUL, as bytes.
fn wide_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(Some(0)).flat_map(|c| c.to_le_bytes()).collect()
}

/// CF_HTML: a header of byte offsets into the UTF-8 that follows.
fn html_document(html: &str) -> Vec<u8> {
    let head = |a: usize, b: usize, c: usize, d: usize| format!("Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n");
    let pre = "<html><body>\r\n<!--StartFragment-->";
    let post = "<!--EndFragment-->\r\n</body></html>";
    let hl = head(0, 0, 0, 0).len();
    let (sh, sf) = (hl, hl + pre.len());
    let (ef, eh) = (sf + html.len(), sf + html.len() + post.len());
    let mut d = format!("{}{pre}{html}{post}", head(sh, eh, sf, ef)).into_bytes();
    d.push(0);
    d
}

/// A file: URL as a Windows path, or None for any other URL.
fn path_of_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let mut p = percent_decoded(rest);
    if let Some(r) = p.strip_prefix("localhost/") {
        p = format!("/{r}");
    }
    if p.starts_with('/') {
        if p.len() > 2 && p.as_bytes()[2] == b':' {
            p.remove(0);
        }
    } else {
        p = format!("//{p}");
    }
    Some(p.replace('/', "\\"))
}

fn percent_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let mut out = Vec::with_capacity(b.len());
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
    String::from_utf8_lossy(&out).into_owned()
}

fn reg(name: &str) -> u16 {
    rdil_sys::clipboard::register_format(name) as u16
}

/// What a drag out offers, format by format.
pub fn entries_for(out: &DragOut) -> Vec<(u16, Vec<u8>)> {
    let mut es: Vec<(u16, Vec<u8>)> = Vec::new();
    let mut urls = out.urls.clone();
    for (mime, value) in &out.data {
        match mime.as_str() {
            "text/plain" => es.push((dd::CF_UNICODETEXT, wide_bytes(value))),
            "text/html" => es.push((reg("HTML Format"), html_document(value))),
            "image/png" => es.push((reg("PNG"), value.clone().into_bytes())),
            _ => {
                es.push((reg(mime), value.clone().into_bytes()));
                if mime == "text/uri-list" {
                    // its lines are URLs too
                    for line in value.lines() {
                        let line = line.trim_end_matches('\r');
                        if !line.is_empty() && !line.starts_with('#') {
                            urls.push(line.to_string());
                        }
                    }
                }
            }
        }
    }
    // files as Explorer drops them; any other URL as a browser's link
    let mut all: Vec<u16> = Vec::new();
    let mut link = String::new();
    for u in &urls {
        match path_of_url(u) {
            Some(p) => {
                all.extend(p.encode_utf16());
                all.push(0);
            }
            None if link.is_empty() => link = u.clone(),
            None => {}
        }
    }
    if !all.is_empty() {
        all.push(0);
        let mut buf = Vec::new();
        for v in [20u32, 0, 0, 0, 1] {
            buf.extend_from_slice(&v.to_le_bytes()); // DROPFILES: pFiles, pt, fNC, fWide
        }
        for c in all {
            buf.extend_from_slice(&c.to_le_bytes());
        }
        es.push((dd::CF_HDROP, buf));
        es.push((reg("Preferred DropEffect"), dd::DROPEFFECT_COPY.to_le_bytes().to_vec()));
    }
    if !link.is_empty() {
        es.push((reg("UniformResourceLocatorW"), wide_bytes(&link)));
        let mut a = link.into_bytes();
        a.push(0);
        es.push((reg("UniformResourceLocator"), a));
    }
    es
}

/// The waiting drag, taken.
pub fn take_waiting() -> Option<DragOut> {
    WAITING.with(|wt| wt.borrow_mut().take())
}

/// DoDragDrop for it: modal, the host not borrowed. Answers the effect it was taken with
/// (0: not dropped).
pub fn run(out: &DragOut) -> u32 {
    // let go already -- a flick shorter than a frame: there is nothing to drag out
    if !dd::any_button_held() {
        return 0;
    }
    let mut ok = out.supported as u32 & (dd::DROPEFFECT_COPY | dd::DROPEFFECT_MOVE | dd::DROPEFFECT_LINK);
    if ok == 0 {
        ok = dd::DROPEFFECT_COPY;
    }
    let (_, effect) = dd::do_drag_drop(entries_for(out), ok, &mut |id| LIVE.with(|l| l.set(id)));
    effect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_are_paths() {
        assert_eq!(path_of_url("file:///C:/a%20b/c.txt").as_deref(), Some("C:\\a b\\c.txt"));
        assert_eq!(path_of_url("file://server/share/x").as_deref(), Some("\\\\server\\share\\x"));
        assert_eq!(path_of_url("file://localhost/C:/x").as_deref(), Some("C:\\x"));
        assert_eq!(path_of_url("https://example.com/"), None);
    }
}
