//! The tray on the Mac (DIL's dil_tray_macos.mm): an NSStatusItem in the menu bar with an
//! NSMenu. A click on the item opens the menu, as status items do; with no menu it is a
//! Trigger. There are no balloon messages: [`message`] answers false.
//!
//! The person's clicks are queued here and taken each frame ([`take_events`]); the host's
//! wake ([`set_wake`]) has the loop draw one for them.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::objc::{self, Id, Imp, NSSize, Sel, msg, ns_string, sel};
use std::sync::Mutex;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuItem {
    pub id: String,
    pub text: String,
    pub enabled: bool,
    pub checkable: bool,
    pub checked: bool,
    pub separator: bool,
    /// the id of the item this one is in; "" the top level
    pub parent: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub visible: bool,
    /// straight RGBA; empty: the app's own icon
    pub rgba: Vec<u8>,
    pub w: i32,
    pub h: i32,
    pub tooltip: String,
    pub title: String,
    pub menu: Vec<MenuItem>,
}

/// What the person did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// a click on an item with no menu (rdil-tray's Reason::Trigger)
    Clicked,
    /// a menu item's id
    Triggered(String),
}

struct Live {
    item: usize,
    target: usize,
    /// the ids of the menu as made, by tag - 1
    ids: Vec<String>,
}

static LIVE: Mutex<Live> = Mutex::new(Live { item: 0, target: 0, ids: Vec::new() });
static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static WAKE: Mutex<Option<fn()>> = Mutex::new(None);

/// What has the loop draw a frame for a click (the host's).
pub fn set_wake(f: fn()) {
    *WAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

fn heard(e: Event) {
    EVENTS.lock().unwrap_or_else(|e| e.into_inner()).push(e);
    let w = *WAKE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(w) = w {
        w();
    }
}

/// The clicks since the last call.
pub fn take_events() -> Vec<Event> {
    std::mem::take(&mut *EVENTS.lock().unwrap_or_else(|e| e.into_inner()))
}

extern "C" fn clicked(_this: Id, _sel: Sel, _sender: Id) {
    heard(Event::Clicked);
}

extern "C" fn picked(_this: Id, _sel: Sel, item: Id) {
    let tag: isize = msg!(isize; item, "tag");
    let id = {
        let l = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        if tag >= 1 { l.ids.get(tag as usize - 1).cloned() } else { None }
    };
    if let Some(id) = id {
        heard(Event::Triggered(id));
    }
}

fn target() -> Id {
    let mut l = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    if l.target == 0 {
        static MARK: u8 = 0;
        let name = std::ffi::CString::new(format!("RdilTrayTarget_{:x}", core::ptr::from_ref(&MARK) as usize)).unwrap_or_default();
        let cls = match objc::ClassBuilder::new(&name, c"NSObject") {
            Some(mut b) => {
                unsafe {
                    b.add(sel!("clicked:"), core::mem::transmute::<*const (), Imp>(clicked as *const ()), c"v@:@");
                    b.add(sel!("picked:"), core::mem::transmute::<*const (), Imp>(picked as *const ()), c"v@:@");
                }
                b.register()
            }
            None => objc::class(&name),
        };
        let a: Id = msg!(Id; cls, "alloc");
        l.target = msg!(Id; a, "init") as usize;
    }
    l.target as Id
}

/// 18 x 18 points of the RGBA, or of the app's own icon.
fn image_of(s: &State) -> Id {
    let size = NSSize { w: 18.0, h: 18.0 };
    if s.rgba.is_empty() || s.w <= 0 || s.h <= 0 {
        let app: Id = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
        let icon: Id = msg!(Id; app, "applicationIconImage");
        if icon.is_null() {
            return icon;
        }
        let copy: Id = msg!(Id; icon, "copy");
        msg!((); copy, "setSize:", size => NSSize);
        return objc::autorelease(copy);
    }
    let a: Id = msg!(Id; objc::class(c"NSBitmapImageRep"), "alloc");
    let rep: Id = msg!(Id; a, "initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bitmapFormat:bytesPerRow:bitsPerPixel:",
        core::ptr::null_mut::<*mut u8>() => *mut *mut u8, s.w as isize => isize, s.h as isize => isize, 8isize => isize, 4isize => isize,
        objc::YES => objc::Bool, objc::NO => objc::Bool, ns_string("NSDeviceRGBColorSpace") => Id,
        2usize => usize /* NSBitmapFormatAlphaNonpremultiplied */, (s.w * 4) as isize => isize, 32isize => isize);
    if rep.is_null() {
        return rep;
    }
    let data: *mut u8 = msg!(*mut u8; rep, "bitmapData");
    if !data.is_null() {
        unsafe { core::ptr::copy_nonoverlapping(s.rgba.as_ptr(), data, s.rgba.len()) };
    }
    let a: Id = msg!(Id; objc::class(c"NSImage"), "alloc");
    let img: Id = msg!(Id; a, "initWithSize:", size => NSSize);
    msg!((); img, "addRepresentation:", rep => Id);
    objc::release(rep);
    objc::autorelease(img)
}

/// Nested only so deep, and an item whose id is already a submenu above it opens none: a
/// duplicate id could make an item its own submenu (DIL's review 2026-11-06b).
const MAX_LEVELS: usize = 16;

fn menu_for(items: &[MenuItem], parent: &str, level: usize, above: &mut Vec<String>, target: Id) -> Id {
    let a: Id = msg!(Id; objc::class(c"NSMenu"), "alloc");
    let m: Id = msg!(Id; a, "init");
    msg!((); m, "setAutoenablesItems:", objc::NO => objc::Bool);
    for (i, it) in items.iter().enumerate() {
        if it.parent != parent {
            continue;
        }
        if it.separator {
            let sep: Id = msg!(Id; objc::class(c"NSMenuItem"), "separatorItem");
            msg!((); m, "addItem:", sep => Id);
            continue;
        }
        let a: Id = msg!(Id; objc::class(c"NSMenuItem"), "alloc");
        let mi: Id = msg!(Id; a, "initWithTitle:action:keyEquivalent:", ns_string(&it.text) => Id, sel!("picked:") => Sel, ns_string("") => Id);
        msg!((); mi, "setTarget:", target => Id);
        msg!((); mi, "setTag:", (i + 1) as isize => isize);
        msg!((); mi, "setEnabled:", objc::yes(it.enabled) => objc::Bool);
        if it.checkable {
            msg!((); mi, "setState:", isize::from(it.checked) => isize);
        }
        let children = level + 1 < MAX_LEVELS && !it.id.is_empty() && !above.contains(&it.id) && items.iter().any(|c| c.parent == it.id);
        if children {
            above.push(it.id.clone());
            let sub = menu_for(items, &it.id, level + 1, above, target);
            above.pop();
            msg!((); mi, "setSubmenu:", sub => Id);
            objc::release(sub);
        }
        msg!((); m, "addItem:", mi => Id);
        objc::release(mi);
    }
    m
}

fn status_bar() -> Id {
    msg!(Id; objc::class(c"NSStatusBar"), "systemStatusBar")
}

/// Shows, changes or takes away the item. On the main thread.
pub fn update(s: &State) {
    let _pool = objc::Pool::new();
    if !s.visible {
        let mut l = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        if l.item != 0 {
            msg!((); status_bar(), "removeStatusItem:", l.item as Id => Id);
            objc::release(l.item as Id);
            l.item = 0;
        }
        return;
    }
    let t = target();
    let item = {
        let mut l = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        if l.item == 0 {
            // NSSquareStatusItemLength
            let i: Id = msg!(Id; status_bar(), "statusItemWithLength:", -2.0f64 => f64);
            l.item = objc::retain(i) as usize;
        }
        l.ids = s.menu.iter().map(|m| m.id.clone()).collect();
        l.item as Id
    };
    let b: Id = msg!(Id; item, "button");
    msg!((); b, "setImage:", image_of(s) => Id);
    let tip = match (s.title.is_empty(), s.tooltip.is_empty()) {
        (true, _) => s.tooltip.clone(),
        (false, true) => s.title.clone(),
        (false, false) => format!("{}\n{}", s.title, s.tooltip),
    };
    msg!((); b, "setToolTip:", ns_string(&tip) => Id);
    if s.menu.is_empty() {
        msg!((); item, "setMenu:", core::ptr::null_mut::<core::ffi::c_void>() => Id);
        msg!((); b, "setTarget:", t => Id);
        msg!((); b, "setAction:", sel!("clicked:") => Sel);
    } else {
        let m = menu_for(&s.menu, "", 0, &mut Vec::new(), t);
        msg!((); item, "setMenu:", m => Id);
        objc::release(m);
    }
}

/// The item as it is: (shown, its menu's titles at the top level) -- for tests.
pub fn shown_menu() -> Option<Vec<String>> {
    let _pool = objc::Pool::new();
    let item = LIVE.lock().unwrap_or_else(|e| e.into_inner()).item as Id;
    if item.is_null() {
        return None;
    }
    let m: Id = msg!(Id; item, "menu");
    if m.is_null() {
        return Some(Vec::new());
    }
    let items: Id = msg!(Id; m, "itemArray");
    Some(objc::array_items(items).into_iter().map(|i| objc::string_of(msg!(Id; i, "title"))).collect())
}

/// Clicks the item's menu entry at `path` (indices down the submenus) as the person would:
/// its action sent to its target -- for tests.
pub fn press(path: &[usize]) -> bool {
    let _pool = objc::Pool::new();
    let item = LIVE.lock().unwrap_or_else(|e| e.into_inner()).item as Id;
    if item.is_null() {
        return false;
    }
    let mut m: Id = msg!(Id; item, "menu");
    if m.is_null() {
        // no menu: the button's own click
        let b: Id = msg!(Id; item, "button");
        msg!((); b, "performClick:", core::ptr::null_mut::<core::ffi::c_void>() => Id);
        return true;
    }
    let mut mi: Id = core::ptr::null_mut();
    for (k, &i) in path.iter().enumerate() {
        if m.is_null() {
            return false;
        }
        let n: isize = msg!(isize; m, "numberOfItems");
        if i as isize >= n {
            return false;
        }
        mi = msg!(Id; m, "itemAtIndex:", i as isize => isize);
        if k + 1 < path.len() {
            m = msg!(Id; mi, "submenu");
        }
    }
    if mi.is_null() {
        return false;
    }
    let at: isize = msg!(isize; m, "indexOfItem:", mi => Id);
    msg!((); m, "performActionForItemAtIndex:", at => isize);
    true
}
