//! The application (DIL's dil_desktop_cocoa.mm, "The application and its menus"):
//! NSApplication with its delegate, the standard menus (the app menu, Edit routed to the
//! focused field, Window) with the app's own between Edit and Window, and the system's
//! look (dark mode, the accent, the 24-hour clock).

#![allow(clippy::undocumented_unsafe_blocks, clippy::missing_transmute_annotations, unused_unsafe)]

use super::appkit::{self, EditCommand, Event};
use super::objc::{self, Bool, Id, Imp, NO, Sel, YES, msg, sel};
use core::ptr::null_mut;
use std::cell::Cell;

/// One of the app's own menu items (a DIL MenuBar).
#[derive(Clone, Debug, Default)]
pub struct MenuItem {
    pub title: String,
    /// DIL's spelling: "Ctrl+S", "Ctrl+Shift+Z", "F5" (Ctrl is ⌘)
    pub shortcut: String,
    pub enabled: bool,
    pub checkable: bool,
    pub checked: bool,
    pub separator: bool,
    /// handed back in [`Event::MenuItem`]
    pub id: i32,
    pub children: Vec<MenuItem>,
}

/// The system's look.
#[derive(Clone, Copy, Debug, Default)]
pub struct Appearance {
    pub dark: bool,
    /// 0xAABBGGRR; 0 when there is none
    pub accent: u32,
    pub clock_24h: bool,
    pub reduce_motion: bool,
    pub high_contrast: bool,
}

thread_local! {
    static DELEGATE: Cell<Id> = const { Cell::new(null_mut()) };
    static MAIN_MENU: Cell<Id> = const { Cell::new(null_mut()) };
    static APP_MENUS: Cell<isize> = const { Cell::new(0) };
    static QUITTING: Cell<bool> = const { Cell::new(false) };
    static SHOULD_QUIT: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
    static QUIT_ASKS: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
    /// applicationShouldTerminate answered "later": quit_answer() ends it
    static QUIT_WAITS: Cell<bool> = const { Cell::new(false) };
}

const APP_MENUS_AT: isize = 2;
const CMD: usize = 1 << 20;
const SHIFT: usize = 1 << 17;
const OPTION: usize = 1 << 19;
const CONTROL: usize = 1 << 18;

fn app() -> Id {
    msg!(Id; objc::class(c"NSApplication"), "sharedApplication")
}

macro_rules! imp {
    ($f:expr) => {
        unsafe { core::mem::transmute::<*const (), Imp>($f as *const ()) }
    };
}

fn delegate_class() -> objc::Class {
    static MARK: u8 = 0;
    let name = std::ffi::CString::new(format!("RdilAppDelegate_{:x}", core::ptr::from_ref(&MARK) as usize)).unwrap_or_default();
    let mut b = objc::ClassBuilder::new(&name, c"NSObject").expect("NSObject");
    b.add_protocol(c"NSApplicationDelegate");
    b.add_protocol(c"NSMenuItemValidation");
    unsafe {
        for (s, f) in [
            (sel!("applicationDidFinishLaunching:"), a_did_finish as extern "C" fn(Id, Sel, Id)),
            (sel!("lookChanged:"), a_look_changed),
            (sel!("applicationDidBecomeActive:"), a_became_active),
            (sel!("applicationDidResignActive:"), a_resigned_active),
            (sel!("applicationDidHide:"), a_hid),
            (sel!("applicationDidUnhide:"), a_unhid),
            (sel!("screensChanged:"), a_screens),
            (sel!("otherAppActivated:"), a_other_app),
            (sel!("appItem:"), a_app_item),
            (sel!("dilUndo:"), a_undo),
            (sel!("dilRedo:"), a_redo),
            (sel!("dilCut:"), a_cut),
            (sel!("dilCopy:"), a_copy),
            (sel!("dilPaste:"), a_paste),
            (sel!("dilSelectAll:"), a_select_all),
            (sel!("toggleFullScreenItem:"), a_toggle_full),
            (sel!("closeKeyWindow:"), a_close_key),
        ] {
            b.add(s, imp!(f), c"v@:@");
        }
        b.add(sel!("observeValueForKeyPath:ofObject:change:context:"), imp!(a_observe as extern "C" fn(Id, Sel, Id, Id, Id, *mut core::ffi::c_void)), c"v@:@@@^v");
        b.add(sel!("application:openURLs:"), imp!(a_open_urls as extern "C" fn(Id, Sel, Id, Id)), c"v@:@@");
        b.add(sel!("applicationShouldTerminate:"), imp!(a_should_terminate as extern "C" fn(Id, Sel, Id) -> usize), c"Q@:@");
        b.add(sel!("applicationShouldTerminateAfterLastWindowClosed:"), imp!(a_no as extern "C" fn(Id, Sel, Id) -> Bool), c"c@:@");
        b.add(sel!("applicationSupportsSecureRestorableState:"), imp!(a_yes as extern "C" fn(Id, Sel, Id) -> Bool), c"c@:@");
        b.add(sel!("applicationShouldHandleReopen:hasVisibleWindows:"), imp!(a_reopen as extern "C" fn(Id, Sel, Id, Bool) -> Bool), c"c@:@c");
        b.add(sel!("validateMenuItem:"), imp!(a_validate as extern "C" fn(Id, Sel, Id) -> Bool), c"c@:@");
    }
    b.register()
}

extern "C" fn a_no(_: Id, _: Sel, _: Id) -> Bool {
    NO
}
extern "C" fn a_yes(_: Id, _: Sel, _: Id) -> Bool {
    YES
}

fn observe(center: Id, this: Id, selector: Sel, name: &str) {
    msg!((); center, "addObserver:selector:name:object:", this => Id, selector => Sel, objc::ns_string(name) => Id, null_mut() => Id);
}

extern "C" fn a_did_finish(this: Id, _: Sel, _: Id) {
    let _pool = objc::Pool::new();
    // the system's look, followed live
    msg!((); app(), "addObserver:forKeyPath:options:context:", this => Id, objc::ns_string("effectiveAppearance") => Id, 0usize => usize, null_mut() => *mut core::ffi::c_void);
    let nc: Id = msg!(Id; objc::class(c"NSNotificationCenter"), "defaultCenter");
    let look = sel!("lookChanged:");
    for n in ["NSSystemColorsDidChangeNotification", "NSCurrentLocaleDidChangeNotification", "NSSystemClockDidChangeNotification"] {
        observe(nc, this, look, n);
    }
    observe(nc, this, sel!("screensChanged:"), "NSApplicationDidChangeScreenParametersNotification");
    let dc: Id = msg!(Id; objc::class(c"NSDistributedNotificationCenter"), "defaultCenter");
    for n in ["AppleColorPreferencesChangedNotification", "AppleInterfaceThemeChangedNotification"] {
        observe(dc, this, look, n);
    }
    let ws: Id = msg!(Id; objc::class(c"NSWorkspace"), "sharedWorkspace");
    let wnc: Id = msg!(Id; ws, "notificationCenter");
    observe(wnc, this, sel!("otherAppActivated:"), "NSWorkspaceDidActivateApplicationNotification");
    install_press_watch();
}

extern "C" fn a_observe(_: Id, _: Sel, _: Id, _: Id, _: Id, _: *mut core::ffi::c_void) {
    appkit::push_event(Event::Appearance);
}

extern "C" fn a_look_changed(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::Appearance);
}

extern "C" fn a_became_active(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::AppActive(true));
}

extern "C" fn a_resigned_active(_: Id, _: Sel, _: Id) {
    // a press elsewhere and another app made active close a bar's (the global monitor,
    // otherAppActivated:)
    if !appkit::only_bar_popups() {
        appkit::push_event(Event::DismissPopups);
    }
    appkit::push_event(Event::AppActive(false));
}

extern "C" fn a_hid(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::AppHidden(true));
}

extern "C" fn a_unhid(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::AppHidden(false));
}

extern "C" fn a_screens(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::Screens);
}

extern "C" fn a_other_app(_: Id, _: Sel, n: Id) {
    let info: Id = msg!(Id; n, "userInfo");
    let ra: Id = msg!(Id; info, "objectForKey:", objc::ns_string("NSWorkspaceApplicationKey") => Id);
    let pid: i32 = if ra.is_null() { 0 } else { msg!(i32; ra, "processIdentifier") };
    if pid != std::process::id() as i32 {
        appkit::push_event(Event::DismissPopups);
    }
}

extern "C" fn a_open_urls(_: Id, _: Sel, _: Id, urls: Id) {
    let mut paths = Vec::new();
    for u in objc::array_items(urls) {
        if objc::is(msg!(Bool; u, "isFileURL")) {
            paths.push(objc::string_of(msg!(Id; u, "path")));
        } else {
            appkit::push_event(Event::OpenUrl(objc::string_of(msg!(Id; u, "absoluteString"))));
        }
    }
    if !paths.is_empty() {
        appkit::push_event(Event::OpenFiles(paths));
    }
}

/// ⌘Q, the Dock's Quit, logout: the host's hook saves, then Cocoa ends the process (what
/// lets a logout or an AppleScript `quit` see the app go willingly).
extern "C" fn a_should_terminate(_: Id, _: Sel, _: Id) -> usize {
    if QUITTING.get() {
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
    if let Some(f) = SHOULD_QUIT.get()
        && !f()
    {
        return 0;
    }
    QUITTING.set(true);
    1
}

/// What asks the app's windows to close as the system quits it: true when some are up and were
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
extern "C" fn a_reopen(_: Id, _: Sel, _: Id, visible: Bool) -> Bool {
    if !objc::is(visible) {
        appkit::push_event(Event::Reopen);
    }
    YES
}

extern "C" fn a_app_item(_: Id, _: Sel, item: Id) {
    let tag: isize = msg!(isize; item, "tag");
    appkit::push_event(Event::MenuItem(tag as i32));
}

extern "C" fn a_undo(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::Edit(EditCommand::Undo));
}
extern "C" fn a_redo(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::Edit(EditCommand::Redo));
}
extern "C" fn a_cut(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::Edit(EditCommand::Cut));
}
extern "C" fn a_copy(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::Edit(EditCommand::Copy));
}
extern "C" fn a_paste(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::Edit(EditCommand::Paste));
}
extern "C" fn a_select_all(_: Id, _: Sel, _: Id) {
    appkit::push_event(Event::Edit(EditCommand::SelectAll));
}

/// With no field focused, ⌘C and the rest reach the screen as keys (a screen's own
/// shortcut).
extern "C" fn a_validate(_: Id, _: Sel, item: Id) -> Bool {
    let a: Sel = msg!(Sel; item, "action");
    let e = appkit::edit_states();
    let ok = if a == sel!("dilUndo:") {
        e.is_some_and(|e| e.can_undo)
    } else if a == sel!("dilRedo:") {
        e.is_some_and(|e| e.can_redo)
    } else if a == sel!("dilCut:") || a == sel!("dilCopy:") {
        e.is_some_and(|e| e.sel_start != e.sel_end)
    } else if a == sel!("dilPaste:") {
        e.is_some_and(|e| e.can_paste)
    } else if a == sel!("dilSelectAll:") {
        e.is_some()
    } else {
        objc::is(msg!(Bool; item, "isEnabled"))
    };
    objc::yes(ok)
}

extern "C" fn a_toggle_full(_: Id, _: Sel, _: Id) {
    let k: Id = msg!(Id; app(), "keyWindow");
    if !k.is_null() {
        msg!((); k, "toggleFullScreen:", null_mut() => Id);
    }
}

extern "C" fn a_close_key(_: Id, _: Sel, _: Id) {
    let k: Id = msg!(Id; app(), "keyWindow");
    if !k.is_null() {
        msg!((); k, "performClose:", null_mut() => Id);
    }
}

// a press outside the app closes the menus that a press elsewhere closes
static PRESS_DESC: objc::BlockDescriptor = objc::BlockDescriptor::new(c"v@?@");
static PRESS_BLOCK: objc::GlobalBlock = objc::GlobalBlock::new(press_elsewhere as *const core::ffi::c_void, &PRESS_DESC);

extern "C" fn press_elsewhere(_: *mut core::ffi::c_void, _: Id) {
    appkit::push_event(Event::DismissPopups);
}

fn install_press_watch() {
    // left, right and other mouse down
    let mask: u64 = (1 << 1) | (1 << 3) | (1 << 25);
    let m: Id = msg!(Id; objc::class(c"NSEvent"), "addGlobalMonitorForEventsMatchingMask:handler:", mask => u64, PRESS_BLOCK.as_id() => Id);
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

// ---- the menus ----

fn item(title: &str, action: Option<Sel>, key: &str, mods: usize, target: Id) -> Id {
    let a: Id = msg!(Id; objc::class(c"NSMenuItem"), "alloc");
    let i: Id = msg!(Id; a, "initWithTitle:action:keyEquivalent:", objc::ns_string(title) => Id, action.unwrap_or(null_mut()) => Sel, objc::ns_string(key) => Id);
    msg!((); i, "setKeyEquivalentModifierMask:", mods => usize);
    if !target.is_null() {
        msg!((); i, "setTarget:", target => Id);
    }
    objc::autorelease(i)
}

fn separator() -> Id {
    msg!(Id; objc::class(c"NSMenuItem"), "separatorItem")
}

fn new_menu(title: &str) -> Id {
    let a: Id = msg!(Id; objc::class(c"NSMenu"), "alloc");
    objc::autorelease(msg!(Id; a, "initWithTitle:", objc::ns_string(title) => Id))
}

fn add(menu: Id, i: Id) {
    msg!((); menu, "addItem:", i => Id);
}

/// A top-level item holding `menu`, named as it is ("Edit"): what perform_menu finds.
fn submenu_item(menu: Id) -> Id {
    let i = objc::new_object(c"NSMenuItem");
    msg!((); i.id(), "setTitle:", msg!(Id; menu, "title") => Id);
    msg!((); i.id(), "setSubmenu:", menu => Id);
    objc::autorelease(objc::retain(i.id()))
}

/// The NSApplication, its delegate and the standard menus; once, before anything else.
/// `name` is what the app menu says; `regular` false keeps it out of the Dock (tests, an
/// agent). `should_quit` saves what the app keeps and answers whether it may go.
pub fn start(name: &str, regular: bool, should_quit: fn() -> bool) {
    let _pool = objc::Pool::new();
    SHOULD_QUIT.set(Some(should_quit));
    let a = app();
    msg!(Bool; a, "setActivationPolicy:", if regular { 0isize } else { 1isize } => isize);
    let cls = delegate_class();
    let alloc: Id = msg!(Id; cls, "alloc");
    let d: Id = msg!(Id; alloc, "init");
    DELEGATE.set(d);
    msg!((); a, "setDelegate:", d => Id);

    let main = objc::new_object(c"NSMenu");
    // the application menu
    let am = new_menu(name);
    add(am, item(&format!("About {name}"), Some(sel!("orderFrontStandardAboutPanel:")), "", CMD, null_mut()));
    add(am, separator());
    let services = new_menu("Services");
    let si = item("Services", None, "", CMD, null_mut());
    msg!((); si, "setSubmenu:", services => Id);
    msg!((); a, "setServicesMenu:", services => Id);
    add(am, si);
    add(am, separator());
    add(am, item(&format!("Hide {name}"), Some(sel!("hide:")), "h", CMD, null_mut()));
    add(am, item("Hide Others", Some(sel!("hideOtherApplications:")), "h", CMD | OPTION, null_mut()));
    add(am, item("Show All", Some(sel!("unhideAllApplications:")), "", CMD, null_mut()));
    add(am, separator());
    add(am, item(&format!("Quit {name}"), Some(sel!("terminate:")), "q", CMD, null_mut()));
    add(main.id(), submenu_item(am));

    // Edit: routed to the focused field
    let em = new_menu("Edit");
    add(em, item("Undo", Some(sel!("dilUndo:")), "z", CMD, d));
    add(em, item("Redo", Some(sel!("dilRedo:")), "z", CMD | SHIFT, d));
    add(em, separator());
    add(em, item("Cut", Some(sel!("dilCut:")), "x", CMD, d));
    add(em, item("Copy", Some(sel!("dilCopy:")), "c", CMD, d));
    add(em, item("Paste", Some(sel!("dilPaste:")), "v", CMD, d));
    add(em, item("Select All", Some(sel!("dilSelectAll:")), "a", CMD, d));
    add(em, separator());
    add(em, item("Start Dictation…", Some(sel!("startDictation:")), "", CMD, null_mut()));
    add(em, item("Emoji & Symbols", Some(sel!("orderFrontCharacterPalette:")), " ", CMD | CONTROL, null_mut()));
    add(main.id(), submenu_item(em));

    // Window
    let wm = new_menu("Window");
    add(wm, item("Minimize", Some(sel!("performMiniaturize:")), "m", CMD, null_mut()));
    add(wm, item("Zoom", Some(sel!("performZoom:")), "", CMD, null_mut()));
    add(wm, item("Enter Full Screen", Some(sel!("toggleFullScreenItem:")), "f", CMD | CONTROL, d));
    add(wm, item("Close", Some(sel!("closeKeyWindow:")), "w", CMD, d));
    add(wm, separator());
    add(wm, item("Bring All to Front", Some(sel!("arrangeInFront:")), "", CMD, null_mut()));
    add(main.id(), submenu_item(wm));
    msg!((); a, "setWindowsMenu:", wm => Id);

    msg!((); a, "setMainMenu:", main.id() => Id);
    MAIN_MENU.set(objc::retain(main.id()));
    msg!((); a, "finishLaunching");
}

/// DIL's spelling of a shortcut -> a key equivalent and its modifier mask (Ctrl is ⌘).
pub fn parse_shortcut(s: &str) -> Option<(String, usize)> {
    let mut mask = 0;
    let mut last = "";
    // "Ctrl++" names the + key
    let parts: Vec<&str> = if let Some(rest) = s.strip_suffix("++") { rest.split('+').chain(["+"]).collect() } else { s.split('+').collect() };
    for p in parts {
        match p {
            "Ctrl" => mask |= CMD,
            "Meta" => mask |= CONTROL,
            "Shift" => mask |= SHIFT,
            "Alt" => mask |= OPTION,
            other => last = other,
        }
    }
    let c: char = match last {
        "" => return None,
        l if l.chars().count() == 1 => l.chars().next()?.to_ascii_lowercase(),
        l if l.len() >= 2 && l.starts_with('F') && l[1..].chars().all(|c| c.is_ascii_digit()) => char::from_u32(0xF704 + l[1..].parse::<u32>().ok()? - 1)?,
        "Left" => '\u{F702}',
        "Right" => '\u{F703}',
        "Up" => '\u{F700}',
        "Down" => '\u{F701}',
        "Del" | "Delete" => '\u{7f}',
        "Backspace" => '\u{8}',
        "Return" | "Enter" => '\r',
        "Esc" | "Escape" => '\u{1b}',
        "Space" => ' ',
        "Tab" => '\t',
        "Home" => '\u{F729}',
        "End" => '\u{F72B}',
        "PgUp" => '\u{F72C}',
        "PgDown" => '\u{F72D}',
        _ => return None,
    };
    Some((c.to_string(), mask))
}

fn build_menu(items: &[MenuItem], title: &str) -> Id {
    let m = new_menu(title);
    msg!((); m, "setAutoenablesItems:", NO => Bool);
    let d = DELEGATE.get();
    for it in items {
        if it.separator {
            add(m, separator());
            continue;
        }
        let key = if it.shortcut.is_empty() { None } else { parse_shortcut(&it.shortcut) };
        let action = it.children.is_empty().then(|| sel!("appItem:"));
        let mi = item(&it.title, action, key.as_ref().map_or("", |k| k.0.as_str()), key.as_ref().map_or(0, |k| k.1), d);
        msg!((); mi, "setTag:", it.id as isize => isize);
        msg!((); mi, "setEnabled:", objc::yes(it.enabled) => Bool);
        if it.checkable {
            msg!((); mi, "setState:", if it.checked { 1isize } else { 0 } => isize);
        }
        if !it.children.is_empty() {
            msg!((); mi, "setSubmenu:", build_menu(&it.children, &it.title) => Id);
        }
        add(m, mi);
    }
    m
}

/// The app's own menus, between Edit and Window; replaces the ones set before.
pub fn set_app_menus(menus: &[MenuItem]) {
    let main = MAIN_MENU.get();
    if main.is_null() {
        return;
    }
    let _pool = objc::Pool::new();
    for _ in 0..APP_MENUS.get() {
        msg!((); main, "removeItemAtIndex:", APP_MENUS_AT => isize);
    }
    APP_MENUS.set(0);
    for (k, m) in menus.iter().enumerate() {
        let top = item(&m.title, None, "", 0, null_mut());
        msg!((); top, "setSubmenu:", build_menu(&m.children, &m.title) => Id);
        msg!((); main, "insertItem:atIndex:", top => Id, APP_MENUS_AT + k as isize => isize);
    }
    APP_MENUS.set(menus.len() as isize);
}

/// Performs the menu bar's item at `path` ("File/Open", by titles) as a click on it would
/// (tests). False when there is none or it is disabled.
pub fn perform_menu(path: &str) -> bool {
    let _pool = objc::Pool::new();
    let mut menu: Id = msg!(Id; app(), "mainMenu");
    let parts: Vec<&str> = path.split('/').collect();
    for (k, p) in parts.iter().enumerate() {
        if menu.is_null() {
            return false;
        }
        let i: isize = msg!(isize; menu, "indexOfItemWithTitle:", objc::ns_string(p) => Id);
        if i < 0 {
            return false;
        }
        let it: Id = msg!(Id; menu, "itemAtIndex:", i => isize);
        if k + 1 == parts.len() {
            msg!((); menu, "update");
            if !objc::is(msg!(Bool; it, "isEnabled")) {
                return false;
            }
            msg!((); menu, "performActionForItemAtIndex:", i => isize);
            return true;
        }
        menu = msg!(Id; it, "submenu");
    }
    false
}

/// The titles of the menu bar's menus and their items, for a test to read.
pub fn menu_titles() -> Vec<(String, Vec<String>)> {
    let _pool = objc::Pool::new();
    let menu: Id = msg!(Id; app(), "mainMenu");
    if menu.is_null() {
        return Vec::new();
    }
    let items = objc::array_items(msg!(Id; menu, "itemArray"));
    items
        .into_iter()
        .map(|i| {
            let sub: Id = msg!(Id; i, "submenu");
            let title = if sub.is_null() { objc::string_of(msg!(Id; i, "title")) } else { objc::string_of(msg!(Id; sub, "title")) };
            let kids = if sub.is_null() { Vec::new() } else { objc::array_items(msg!(Id; sub, "itemArray")).into_iter().map(|k| objc::string_of(msg!(Id; k, "title"))).collect() };
            (title, kids)
        })
        .collect()
}

// ---- the system's look ----

pub fn appearance() -> Appearance {
    let _pool = objc::Pool::new();
    let mut a = Appearance::default();
    let ap: Id = msg!(Id; app(), "effectiveAppearance");
    if !ap.is_null() {
        let names = objc::ns_array(&[objc::ns_string("NSAppearanceNameAqua"), objc::ns_string("NSAppearanceNameDarkAqua")]);
        let best: Id = msg!(Id; ap, "bestMatchFromAppearancesWithNames:", names => Id);
        a.dark = objc::string_of(best) == "NSAppearanceNameDarkAqua";
        // the accent as this appearance draws it
        let cls = objc::class(c"NSAppearance");
        let was: Id = msg!(Id; cls, "currentAppearance");
        msg!((); cls, "setCurrentAppearance:", ap => Id);
        let accent: Id = msg!(Id; objc::class(c"NSColor"), "controlAccentColor");
        let srgb: Id = msg!(Id; objc::class(c"NSColorSpace"), "sRGBColorSpace");
        let c: Id = if accent.is_null() { null_mut() } else { msg!(Id; accent, "colorUsingColorSpace:", srgb => Id) };
        msg!((); cls, "setCurrentAppearance:", was => Id);
        if !c.is_null() {
            let ch = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u32;
            let (r, g, b) = (ch(msg!(f64; c, "redComponent")), ch(msg!(f64; c, "greenComponent")), ch(msg!(f64; c, "blueComponent")));
            a.accent = 0xFF00_0000 | (b << 16) | (g << 8) | r;
        }
    }
    let loc: Id = msg!(Id; objc::class(c"NSLocale"), "currentLocale");
    let fmt: Id = msg!(Id; objc::class(c"NSDateFormatter"), "dateFormatFromTemplate:options:locale:", objc::ns_string("j") => Id, 0usize => usize, loc => Id);
    a.clock_24h = !fmt.is_null() && !objc::string_of(fmt).contains('a');
    let ws: Id = msg!(Id; objc::class(c"NSWorkspace"), "sharedWorkspace");
    a.reduce_motion = objc::is(msg!(Bool; ws, "accessibilityDisplayShouldReduceMotion"));
    a.high_contrast = objc::is(msg!(Bool; ws, "accessibilityDisplayShouldIncreaseContrast"));
    a
}

/// The user's locale identifier ("en_US").
pub fn locale() -> String {
    let _pool = objc::Pool::new();
    let loc: Id = msg!(Id; objc::class(c"NSLocale"), "currentLocale");
    objc::string_of(msg!(Id; loc, "localeIdentifier"))
}

/// The app's bundle: its resources folder and executable's folder (None outside a bundle).
pub fn bundle_resources() -> Option<String> {
    let _pool = objc::Pool::new();
    let b: Id = msg!(Id; objc::class(c"NSBundle"), "mainBundle");
    let p: Id = msg!(Id; b, "resourcePath");
    (!p.is_null()).then(|| objc::string_of(p))
}

#[cfg(test)]
mod tests {
    use super::parse_shortcut;

    #[test]
    fn shortcuts() {
        assert_eq!(parse_shortcut("Ctrl+S"), Some(("s".into(), 1 << 20)));
        assert_eq!(parse_shortcut("Ctrl+Shift+Z"), Some(("z".into(), (1 << 20) | (1 << 17))));
        assert_eq!(parse_shortcut("F5"), Some(("\u{F708}".into(), 0)));
        assert_eq!(parse_shortcut("Ctrl++"), Some(("+".into(), 1 << 20)));
        assert_eq!(parse_shortcut("Ctrl"), None);
    }
}
