"""Carries dil's macOS changes of 2026-12-27 into rdil: the system's quit asks the Windows first,
a live resize drawn in the transaction that resizes the window, menus closed by a press on a
title bar or a drag of an edge, the entitlements a usage needs under the hardened runtime, and a
name whose marks come apart from their letters (a Mac's volumes) drawn as one letter each.

A record of the edit (each anchor must match once, so it runs once). From rdil's root:
    python tools/macos/carry_1229_quit_resize.py [--write]
"""
import sys

WRITE = '--write' in sys.argv
OUT = {}


def edit(path, pairs):
    raw = open(path, encoding='utf-8', newline='').read()
    crlf = '\r\n' in raw
    s = raw.replace('\r\n', '\n')
    for old, new in pairs:
        n = s.count(old)
        if n != 1:
            sys.exit(f'{path}: {n} matches for {old[:90]!r}')
        s = s.replace(old, new)
    print(f'{path}: {len(pairs)} edits')
    OUT[path] = s.replace('\n', '\r\n') if crlf else s


M = 'crates/rdil-sys/src/macos/'

edit(M + 'app.rs', [
    ("""    static SHOULD_QUIT: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
""", """    static SHOULD_QUIT: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
    static QUIT_ASKS: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
    /// applicationShouldTerminate answered "later": quit_answer() ends it
    static QUIT_WAITS: Cell<bool> = const { Cell::new(false) };
"""),
    ("""    if QUITTING.get() {
        return 1;
    }
    if let Some(f)""", """    if QUITTING.get() {
        return 1;
    }
    if QUIT_WAITS.get() {
        return 2; // asked again while the windows are
    }
    // The app's own windows first, each as its close button asks: one may refuse (work not
    // saved, jobs running). "Later" (2) keeps a logout and an AppleScript `quit` waiting for
    // quit_answer().
    if QUIT_ASKS.get().is_some_and(|f| f()) {
        QUIT_WAITS.set(true);
        return 2;
    }
    if let Some(f)"""),
    ("""/// The Dock icon clicked with the window closed: shown again.
""", """/// What asks the app's windows to close as the system quits it: true when some are up and were
/// asked, and [`quit_answer`] will follow; false to go on at once.
pub fn set_quit_asks(f: fn() -> bool) {
    QUIT_ASKS.set(Some(f));
}

/// The answer to a quit the windows were asked over: go (`should_quit` is asked, and the
/// process ends) or stay. Nothing when no quit waits. Not from inside a frame.
pub fn quit_answer(go: bool) {
    if !QUIT_WAITS.replace(false) {
        return;
    }
    let go = go && SHOULD_QUIT.get().is_none_or(|f| f());
    if go {
        QUITTING.set(true);
    }
    msg!((); app(), "replyToApplicationShouldTerminate:", objc::yes(go) => Bool);
}

/// The Dock icon clicked with the window closed: shown again.
"""),
    ("""PRESS_BLOCK.as_id() => Id);
    objc::retain(m);
}
""", """PRESS_BLOCK.as_id() => Id);
    objc::retain(m);
    let m: Id = msg!(Id; objc::class(c"NSEvent"), "addLocalMonitorForEventsMatchingMask:handler:", mask => u64, BAR_BLOCK.as_id() => Id);
    objc::retain(m);
}

// This app's own title bars: a press there reaches no view of ours, so no frame sees it
// (Windows' WM_NCLBUTTONDOWN). One on a view is the frame's to judge.
static BAR_DESC: objc::BlockDescriptor = objc::BlockDescriptor::new(c"@@?@");
static BAR_BLOCK: objc::GlobalBlock = objc::GlobalBlock::new(press_on_bar as *const core::ffi::c_void, &BAR_DESC);

extern "C" fn press_on_bar(_: *mut core::ffi::c_void, e: Id) -> Id {
    if appkit::on_title_bar(e) {
        appkit::push_event(Event::DismissPopups);
    }
    e
}
"""),
])

edit(M + 'appkit.rs', [
    ("""    static RUNNING: Cell<bool> = const { Cell::new(false) };
""", """    static RUNNING: Cell<bool> = const { Cell::new(false) };
    /// drawing for a step of a live resize: no wait for the display's tick
    static RESIZE_FRAME: Cell<bool> = const { Cell::new(false) };
"""),
    ("""pub(crate) fn timer_fired() {""", """/// Whether the frame being drawn is a live resize's step, which waits for no tick.
pub fn resize_frame() -> bool {
    RESIZE_FRAME.get()
}

pub(crate) fn timer_fired() {"""),
    ("""        b.add(sel!("viewDidEndLiveResize"),""", """        b.add(sel!("viewWillStartLiveResize"), imp!(v_will_start_live_resize as extern "C" fn(Id, Sel)), c"v@:");
        b.add(sel!("viewDidEndLiveResize"),"""),
    ("""            (sel!("windowDidResize:"), d_resized),
""", """            (sel!("windowDidResize:"), d_resized),
            (sel!("windowWillStartLiveResize:"), d_will_start_live_resize),
"""),
    ("""extern "C" fn v_did_end_live_resize(this: Id, _: Sel) {
    msg_super!((); classes().view, this, "viewDidEndLiveResize");
    if let Some(v) = view_id(this) {
        slot(v, |s| s.gl_resized = true);
    }
""", """/// A Metal view's frames shown by the Core Animation transaction that resizes the window, not
/// a refresh after it (metal.rs's present_and_commit).
fn present_with_transaction(v: ViewId, on: bool) {
    if let Some(l) = slot(v, |s| s.metal).filter(|l| !l.is_null()) {
        msg!((); l, "setPresentsWithTransaction:", objc::yes(on) => Bool);
    }
}

extern "C" fn v_will_start_live_resize(this: Id, _: Sel) {
    msg_super!((); classes().view, this, "viewWillStartLiveResize");
    if let Some(v) = view_id(this) {
        present_with_transaction(v, true);
    }
}

extern "C" fn v_did_end_live_resize(this: Id, _: Sel) {
    msg_super!((); classes().view, this, "viewDidEndLiveResize");
    if let Some(v) = view_id(this) {
        present_with_transaction(v, false);
        // the surface made afresh keeps nothing: the frame is drawn even if nothing changed
        slot(v, |s| {
            s.gl_resized = true;
            s.st.resized = true;
        });
    }
"""),
    ("""        note_position(v, w);
    }
    update_size(view_of(v));
}
""", """        note_position(v, w);
    }
    let view = view_of(v);
    update_size(view);
    // A step of a live resize, drawn before AppKit commits the window's new size: left to the
    // loop, the window was shown at the new size with the last frame stretched over it.
    if !view.is_null() && objc::is(msg!(Bool; view, "inLiveResize")) {
        RESIZE_FRAME.set(true);
        loop_turn();
        RESIZE_FRAME.set(false);
    }
}

/// A drag of the window's edge, which no view is told of: its menus close, as on Windows
/// (WM_ENTERSIZEMOVE).
extern "C" fn d_will_start_live_resize(this: Id, _: Sel, _: Id) {
    push_event(Event::DismissPopups);
    if let Some(v) = delegate_view(this) {
        dirty(v);
    }
}

/// Whether a press is on the frame of a window of ours: its title bar, not a view of ours.
pub(crate) fn on_title_bar(e: Id) -> bool {
    let w: Id = msg!(Id; e, "window");
    if w.is_null() || !with(|s| s.slots.iter().flatten().any(|x| x.window.id() == w && matches!(x.kind, Kind::Main | Kind::Child))) {
        return false;
    }
    let content: Id = msg!(Id; w, "contentView");
    let frame: Id = if content.is_null() { null_mut() } else { msg!(Id; content, "superview") };
    if frame.is_null() {
        return false;
    }
    let at = msg!(NSPoint; e, "locationInWindow");
    let hit: Id = msg!(Id; frame, "hitTest:", at => NSPoint);
    hit.is_null() || !objc::is(msg!(Bool; hit, "isKindOfClass:", classes().view => Id))
}
"""),
    ("""    msg!((); v, "setLayerContentsRedrawPolicy:", REDRAW_DURING_VIEW_RESIZE => isize);
""", """    msg!((); v, "setLayerContentsRedrawPolicy:", REDRAW_DURING_VIEW_RESIZE => isize);
    // A frame of another size than the view (none could be drawn for a resize) is not
    // stretched to it: NSViewLayerContentsPlacementTopLeft.
    msg!((); v, "setLayerContentsPlacement:", 11isize => isize);
"""),
])

edit('crates/rdil-sys/src/metal.rs', [
    ("""        if !self.drawable.is_null() {
            msg!((); self.cb, "presentDrawable:", self.drawable => Id);
        }
        let cb = self.commit_now();
        release(cb);
""", """        let layer: Id = if self.drawable.is_null() { null_mut() } else { msg!(Id; self.drawable, "layer") };
        // A live resize: shown by the Core Animation transaction that resizes the window, which
        // wants it presented here, once its commands are scheduled.
        let in_transaction = !layer.is_null() && msg!(bool; layer, "presentsWithTransaction");
        if !self.drawable.is_null() && !in_transaction {
            msg!((); self.cb, "presentDrawable:", self.drawable => Id);
        }
        let cb = self.commit_now();
        if in_transaction {
            msg!((); cb, "waitUntilScheduled");
            msg!((); self.drawable, "present");
        }
        release(cb);
"""),
])

edit('crates/rdil-host-macos/src/app.rs', [
    ("""    ended: bool,
""", """    ended: bool,
    /// The system's quit, held while the app's windows are asked to close: until when (0:
    /// none is held), and the answer to give it once the loop's turn is over.
    quit_asked_until: f64,
    quit_answer: Option<bool>,
"""),
    ("""        ended: false,
""", """        ended: false,
        quit_asked_until: 0.0,
        quit_answer: None,
"""),
    ("        !self.tick_wait || !ak::link_on()", "        ak::resize_frame() || !self.tick_wait || !ak::link_on()"),
    ("""        if self.quit || QUIT.load(Ordering::Acquire) {
            self.ended = true;
            return false;
        }
        let due_again""", """        if self.quit || QUIT.load(Ordering::Acquire) {
            if self.quit_asked_until > 0.0 {
                // The app ended itself over the closes the system's quit asked for (its last
                // window went): the quit goes on, and Cocoa ends the process.
                self.quit_asked_until = 0.0;
                self.quit_answer = Some(true);
                return true;
            }
            self.ended = true;
            return false;
        }
        if self.quit_asked_until > 0.0 {
            // Every window down: the quit goes on. One still up after its moment: it refused (a
            // question of its own is open), and the quit is off.
            if rdil_ui::window::count(&self.cx) == 0 {
                self.quit_asked_until = 0.0;
                self.quit_answer = Some(true);
                return true;
            }
            if ak::now() >= self.quit_asked_until {
                self.quit_asked_until = 0.0;
                self.quit_answer = Some(false);
            } else {
                self.dirty = true; // frames until then: the closes are done in them
            }
        }
        let due_again"""),
    ("""    if with_host(AppLoop::tick) == Some(false) {
        ak::stop();
    }
}
""", """    if with_host(AppLoop::tick) == Some(false) {
        ak::stop();
    }
    // outside the loop's turn: it asks should_quit(), which takes the loop
    if let Some(go) = with_host(|l| l.quit_answer.take()).flatten() {
        mac_app::quit_answer(go);
    }
}

/// The system's quit: every Window up is asked as its close button asks (onClosing may refuse,
/// to ask about work not saved); tick() answers once they are down, or says no when one stays.
fn quit_asks() -> bool {
    with_host(|l| {
        if l.ended || rdil_ui::window::count(&l.cx) == 0 {
            return false;
        }
        rdil_ui::window::close_all(&mut l.cx);
        l.quit_asked_until = ak::now() + 1.0;
        l.dirty = true;
        ak::request();
        true
    })
    .unwrap_or(false)
}
"""),
    ("""        rdil_ui::window::save_all(&mut l.cx);
        l.save_geometry();
        l.ended = true;
""", """        rdil_ui::window::before_quit(&mut l.cx);
        rdil_ui::window::save_all(&mut l.cx);
        l.save_geometry();
        l.ended = true;
"""),
    ("""!info.agent && !opt.hidden, should_quit);
""", """!info.agent && !opt.hidden, should_quit);
    mac_app::set_quit_asks(quit_asks);
"""),
])

edit('crates/rdil-text/src/normalize.rs', [
    ("""fn compose(v: &mut Vec<u32>) {""", """/// The one letter a letter and a combining mark of U+0300..U+036F after it make, where Unicode
/// has it (NFC's pairs).
pub fn compose_mark(letter: u32, mark: u32) -> Option<u32> {
    if letter >= 0x2000 || !(0x300..=0x36F).contains(&mark) {
        return None;
    }
    Some(compose_pair(letter, mark)).filter(|&c| c != 0)
}

fn compose(v: &mut Vec<u32>) {"""),
])

edit('crates/rdil-render/src/font/mod.rs', [
    ("""/// The code point at `s` and the bytes it took (never 0): a malformed byte is one U+FFFD.
pub(crate) fn utf8_next(t: &[u8], s: usize, end: usize) -> (u32, usize) {
""", """/// The code point at `s` and the bytes it took (never 0): a malformed byte is one U+FFFD.
///
/// On a Mac a letter and the combining marks after it are read as the one letter they make
/// where Unicode has it: its volumes (HFS+, FAT, a share) hand names over taken apart ("c" +
/// U+0327 for a c with a cedilla), and this path, which places no mark by the font's own tables, drew each
/// mark over the letter after it. The bytes are the letter's and its marks'.
pub(crate) fn utf8_next(t: &[u8], s: usize, end: usize) -> (u32, usize) {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let (mut cp, mut n) = utf8_raw(t, s, end);
    #[cfg(target_os = "macos")]
    // (U+0300..U+036F begin with the byte CC or CD)
    while end - (s + n) >= 2 && matches!(t[s + n], 0xCC | 0xCD) && cp >= 0x41 {
        let (mark, m) = utf8_raw(t, s + n, end);
        let Some(one) = rdil_text::normalize::compose_mark(cp, mark) else { break };
        cp = one;
        n += m;
    }
    (cp, n)
}

fn utf8_raw(t: &[u8], s: usize, end: usize) -> (u32, usize) {
"""),
])

edit('rdilc/src/build_macos.rs', [
    ("    push_profile(&dir, &meta, &stage);", "    push_profile(&dir, &meta, &stage, &m.usage);"),
    ("""/// aps-environment it grants (what build-macos.sh embeds and signs with). Both removed
/// without the push feature.
fn push_profile(dir: &Path, meta: &rdil_json::Value, stage: &Path) {""", """/// aps-environment it grants (what build-macos.sh embeds and signs with), and what the
/// hardened runtime wants for each usage the app says it has. Each removed when there is no
/// need of it.
fn push_profile(dir: &Path, meta: &rdil_json::Value, stage: &Path, usage: &[(String, String)]) {
    let mut keys = String::new();
    for (k, _) in usage {
        let key = match k.as_str() {
            "camera" => "com.apple.security.device.camera",
            "microphone" => "com.apple.security.device.audio-input",
            "bluetooth" => "com.apple.security.device.bluetooth",
            // without it every Apple Event the app sends is refused
            _ => "com.apple.security.automation.apple-events",
        };
        keys.push_str(&format!("\\t<key>{key}</key>\\n\\t<true/>\\n"));
    }
    let plist = |keys: &str| format!("<?xml version=\\"1.0\\" encoding=\\"UTF-8\\"?>\\n<!DOCTYPE plist PUBLIC \\"-//Apple//DTD PLIST 1.0//EN\\" \\"http://www.apple.com/DTDs/PropertyList-1.0.dtd\\">\\n<plist version=\\"1.0\\">\\n<dict>\\n{keys}</dict>\\n</plist>\\n");"""),
    ("""        let _ = std::fs::remove_file(&prov);
        let _ = std::fs::remove_file(&ent);
        return;
""", """        let _ = std::fs::remove_file(&prov);
        if keys.is_empty() {
            let _ = std::fs::remove_file(&ent);
        } else {
            write(&ent, plist(&keys).as_bytes());
        }
        return;
"""),
    ("""    let plist = format!("<?xml version=\\"1.0\\" encoding=\\"UTF-8\\"?>\\n<!DOCTYPE plist PUBLIC \\"-//Apple//DTD PLIST 1.0//EN\\" \\"http://www.apple.com/DTDs/PropertyList-1.0.dtd\\">\\n<plist version=\\"1.0\\">\\n<dict>\\n\\t<key>com.apple.developer.aps-environment</key>\\n\\t<string>{env}</string>\\n</dict>\\n</plist>\\n");
    write(&ent, plist.as_bytes());
""", """    keys.push_str(&format!("\\t<key>com.apple.developer.aps-environment</key>\\n\\t<string>{env}</string>\\n"));
    write(&ent, plist(&keys).as_bytes());
"""),
])

if WRITE:
    for path, s in OUT.items():
        open(path, 'w', encoding='utf-8', newline='').write(s)
    print('written')
