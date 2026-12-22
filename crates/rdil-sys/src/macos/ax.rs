//! NSAccessibility for rdil's main view (DIL's dil/support/macos/dil_a11y_cocoa.mm, its
//! Cocoa half): an element class made at run time (a subclass of NSAccessibilityElement),
//! one element a node of the snapshot the host publishes after each frame, answering
//! VoiceOver's questions from it. A press or an increment a client asks for is queued for
//! the host's next frame. The main view is a group holding the top elements.

#![allow(clippy::undocumented_unsafe_blocks, clippy::missing_transmute_annotations, unused_unsafe)]

use super::appkit::{self, ViewId};
use super::objc::{self, Bool, Class, Id, Imp, NO, NSPoint, NSRect, Obj, Sel, YES, msg, msg_super, sel};
use core::ptr::null_mut;
use std::cell::{Cell, RefCell};

/// One node as VoiceOver is told of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AxNode {
    /// "AXButton", "AXCheckBox"...
    pub role: &'static str,
    /// a switch (AXCheckBox with the switch subrole)
    pub switch: bool,
    pub label: String,
    /// said after the label (AXHelp); empty: none
    pub help: String,
    pub value: AxValue,
    pub enabled: bool,
    pub focused: bool,
    /// the view's px, top-left first
    pub frame: (f32, f32, f32, f32),
    /// index into the same list; -1 for a top node
    pub parent: i32,
    pub children: Vec<i32>,
    /// it takes AXPress
    pub pressable: bool,
    /// AXIncrement and AXDecrement step it
    pub adjustable: bool,
    /// the host's key for the item, handed back with an increment
    pub key: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum AxValue {
    #[default]
    None,
    Checked(bool),
    Text(String),
}

/// What changed with a publish, for the notifications VoiceOver listens to.
#[derive(Clone, Debug, Default)]
pub struct AxChange {
    /// nodes came or went, or moved in the tree: the layout changed
    pub structure: bool,
    pub values: Vec<usize>,
    pub titles: Vec<usize>,
    /// said at once (a toast, an alert)
    pub announce: String,
}

#[derive(Default)]
struct Ax {
    nodes: Vec<AxNode>,
    elements: Vec<Obj>,
    focus: i32,
    asked: bool,
    taps: Vec<(f32, f32)>,
    steps: Vec<(u64, i32)>,
}

thread_local! {
    static AX: RefCell<Ax> = RefCell::new(Ax { focus: -1, ..Ax::default() });
    static CLASS: Cell<(Class, isize)> = const { Cell::new((null_mut(), -1)) };
}

macro_rules! imp {
    ($f:expr) => {
        unsafe { core::mem::transmute::<*const (), Imp>($f as *const ()) }
    };
}

fn element_class() -> (Class, isize) {
    let c = CLASS.get();
    if !c.0.is_null() {
        return c;
    }
    static MARK: u8 = 0;
    let name = std::ffi::CString::new(format!("RdilAXElement_{:x}", core::ptr::from_ref(&MARK) as usize)).unwrap_or_default();
    let mut b = objc::ClassBuilder::new(&name, c"NSAccessibilityElement").expect("NSAccessibilityElement");
    b.add_slot(c"rdil");
    let frame = std::ffi::CString::new(format!("{}@:", objc::ENC_RECT)).unwrap_or_default();
    unsafe {
        b.add(sel!("accessibilityRole"), imp!(e_role as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("accessibilitySubrole"), imp!(e_subrole as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("accessibilityLabel"), imp!(e_label as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("accessibilityHelp"), imp!(e_help as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("accessibilityValue"), imp!(e_value as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("isAccessibilityEnabled"), imp!(e_enabled as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("isAccessibilityFocused"), imp!(e_focused as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("isAccessibilityElement"), imp!(e_yes as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("accessibilityFrame"), imp!(e_frame as extern "C" fn(Id, Sel) -> NSRect), &frame);
        b.add(sel!("accessibilityParent"), imp!(e_parent as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("accessibilityChildren"), imp!(e_children as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("accessibilityPerformPress"), imp!(e_press as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("accessibilityPerformIncrement"), imp!(e_increment as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("accessibilityPerformDecrement"), imp!(e_decrement as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("isAccessibilitySelectorAllowed:"), imp!(e_allowed as extern "C" fn(Id, Sel, Sel) -> Bool), c"c@::");
    }
    let cls = b.register();
    let c = (cls, objc::slot_offset(cls, c"rdil"));
    CLASS.set(c);
    c
}

/// The node an element stands for: its index.
fn index(this: Id) -> Option<usize> {
    let v = objc::slot_get(this, CLASS.get().1);
    (v != 0).then(|| v - 1)
}

fn node<R>(this: Id, f: impl FnOnce(&AxNode) -> R) -> Option<R> {
    let i = index(this)?;
    AX.try_with(|a| a.borrow().nodes.get(i).map(f)).ok().flatten()
}

fn element(i: i32) -> Id {
    AX.with(|a| a.borrow().elements.get(i.max(0) as usize).filter(|_| i >= 0).map_or(null_mut(), Obj::id))
}

extern "C" fn e_role(this: Id, _: Sel) -> Id {
    objc::ns_string(node(this, |n| n.role).unwrap_or("AXUnknown"))
}

extern "C" fn e_subrole(this: Id, _: Sel) -> Id {
    if node(this, |n| n.switch).unwrap_or(false) { objc::ns_string("AXSwitch") } else { null_mut() }
}

extern "C" fn e_label(this: Id, _: Sel) -> Id {
    objc::ns_string(&node(this, |n| n.label.clone()).unwrap_or_default())
}

extern "C" fn e_help(this: Id, _: Sel) -> Id {
    match node(this, |n| n.help.clone()) {
        Some(h) if !h.is_empty() => objc::ns_string(&h),
        _ => null_mut(),
    }
}

extern "C" fn e_value(this: Id, _: Sel) -> Id {
    match node(this, |n| n.value.clone()) {
        Some(AxValue::Checked(on)) => msg!(Id; objc::class(c"NSNumber"), "numberWithInt:", i32::from(on) => i32),
        Some(AxValue::Text(t)) => objc::ns_string(&t),
        _ => null_mut(),
    }
}

extern "C" fn e_enabled(this: Id, _: Sel) -> Bool {
    objc::yes(node(this, |n| n.enabled).unwrap_or(false))
}

extern "C" fn e_focused(this: Id, _: Sel) -> Bool {
    objc::yes(node(this, |n| n.focused).unwrap_or(false))
}

extern "C" fn e_yes(_: Id, _: Sel) -> Bool {
    YES
}

/// The view's px, top-left first -> the screen, in points, bottom-left first.
fn screen_frame(px: (f32, f32, f32, f32)) -> NSRect {
    let (w, v) = appkit::native(ViewId::MAIN);
    if w.is_null() || v.is_null() {
        return NSRect::default();
    }
    let k = msg!(f64; w, "backingScaleFactor").max(0.1);
    let r = NSRect::new(f64::from(px.0) / k, f64::from(px.1) / k, f64::from(px.2) / k, f64::from(px.3) / k);
    let r = objc::msg_rect_rect_id(v, sel!("convertRect:toView:"), r, null_mut());
    objc::msg_rect_rect(w, sel!("convertRectToScreen:"), r)
}

extern "C" fn e_frame(this: Id, _: Sel) -> NSRect {
    node(this, |n| n.frame).map_or(NSRect::default(), screen_frame)
}

extern "C" fn e_parent(this: Id, _: Sel) -> Id {
    let p = node(this, |n| n.parent).unwrap_or(-1);
    if p >= 0 { element(p) } else { appkit::native(ViewId::MAIN).1 }
}

extern "C" fn e_children(this: Id, _: Sel) -> Id {
    let kids: Vec<Id> = node(this, |n| n.children.clone()).unwrap_or_default().into_iter().map(element).filter(|e| !e.is_null()).collect();
    objc::ns_array(&kids)
}

fn wake_main() {
    let (_, v) = appkit::native(ViewId::MAIN);
    if !v.is_null() {
        msg!((); v, "setNeedsDisplay:", YES => Bool);
    }
    appkit::request();
}

/// VO-Space, or a client's AXPress: a tap at the node's centre, on the next frame.
extern "C" fn e_press(this: Id, _: Sel) -> Bool {
    let Some((ok, f)) = node(this, |n| (n.enabled, n.frame)) else { return NO };
    if !ok {
        return NO;
    }
    AX.with(|a| a.borrow_mut().taps.push((f.0 + f.2 * 0.5, f.1 + f.3 * 0.5)));
    wake_main();
    YES
}

fn step(this: Id, dir: i32) -> Bool {
    let Some((ok, key)) = node(this, |n| (n.enabled && n.adjustable, n.key)) else { return NO };
    if !ok {
        return NO;
    }
    AX.with(|a| a.borrow_mut().steps.push((key, dir)));
    wake_main();
    YES
}

extern "C" fn e_increment(this: Id, _: Sel) -> Bool {
    step(this, 1)
}

extern "C" fn e_decrement(this: Id, _: Sel) -> Bool {
    step(this, -1)
}

extern "C" fn e_allowed(this: Id, _: Sel, s: Sel) -> Bool {
    if s == sel!("accessibilityPerformPress") {
        return objc::yes(node(this, |n| n.pressable).unwrap_or(false));
    }
    if s == sel!("accessibilityPerformIncrement") || s == sel!("accessibilityPerformDecrement") {
        return objc::yes(node(this, |n| n.adjustable).unwrap_or(false));
    }
    msg_super!(Bool; element_class().0, this, "isAccessibilitySelectorAllowed:", s => Sel)
}

/// As many elements as nodes, each knowing its index.
fn sync_elements(a: &mut Ax) {
    let (cls, off) = element_class();
    while a.elements.len() < a.nodes.len() {
        let alloc: Id = msg!(Id; cls, "alloc");
        let e: Id = msg!(Id; alloc, "init");
        objc::slot_set(e, off, a.elements.len() + 1);
        a.elements.push(Obj(e));
    }
    while a.elements.len() > a.nodes.len() {
        if let Some(e) = a.elements.pop() {
            objc::slot_set(e.id(), off, 0);
        }
    }
}

// ---- the main view's side (appkit's view class forwards here) ----

pub(crate) fn view_children() -> Id {
    let top: Vec<Id> = AX.with(|a| {
        let mut a = a.borrow_mut();
        a.asked = true;
        sync_elements(&mut a);
        a.nodes.iter().enumerate().filter(|(_, n)| n.parent < 0).map(|(i, _)| a.elements[i].id()).collect()
    });
    objc::ns_array(&top)
}

pub(crate) fn view_hit(p: NSPoint) -> Id {
    let frames: Vec<(usize, (f32, f32, f32, f32))> = AX.with(|a| {
        let mut a = a.borrow_mut();
        a.asked = true;
        sync_elements(&mut a);
        a.nodes.iter().map(|n| n.frame).enumerate().collect()
    });
    // the deepest node whose frame holds the point: later nodes are deeper or drawn above
    for (i, f) in frames.into_iter().rev() {
        let r = screen_frame(f);
        if p.x >= r.origin.x && p.y >= r.origin.y && p.x < r.max_x() && p.y < r.max_y() {
            return element(i as i32);
        }
    }
    null_mut()
}

pub(crate) fn view_focused() -> Id {
    let f = AX.with(|a| {
        let mut a = a.borrow_mut();
        a.asked = true;
        sync_elements(&mut a);
        a.focus
    });
    element(f)
}

// ---- the host's side ----

/// VoiceOver on: the main view answers it (its methods are added only now, so an app
/// without ACCESSIBILITY carries none of them). Once, before the window is made.
pub fn install() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(appkit::install_accessibility);
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    fn NSAccessibilityPostNotification(element: Id, name: Id);
    fn NSAccessibilityPostNotificationWithUserInfo(element: Id, name: Id, info: Id);
}

fn post(e: Id, name: &str) {
    if !e.is_null() {
        unsafe { NSAccessibilityPostNotification(e, objc::ns_string(name)) };
    }
}

/// Whether a client (VoiceOver, an accessibility inspector) has asked for the tree, or
/// VoiceOver is running: names are worked out only then.
pub fn wanted() -> bool {
    let asked = AX.with(|a| a.borrow().asked);
    asked || {
        let ws: Id = msg!(Id; objc::class(c"NSWorkspace"), "sharedWorkspace");
        objc::is(msg!(Bool; ws, "isVoiceOverEnabled"))
    }
}

/// The snapshot after a frame, and what changed in it.
pub fn publish(nodes: Vec<AxNode>, focus: i32, change: &AxChange) {
    let _pool = objc::Pool::new();
    let last = AX.with(|a| {
        let mut a = a.borrow_mut();
        a.nodes = nodes;
        sync_elements(&mut a);
        std::mem::replace(&mut a.focus, focus)
    });
    let view = appkit::native(ViewId::MAIN).1;
    for &i in &change.values {
        post(element(i as i32), "AXValueChanged");
    }
    for &i in &change.titles {
        post(element(i as i32), "AXTitleChanged");
    }
    if change.structure {
        post(view, "AXLayoutChanged");
    }
    if !change.announce.is_empty() {
        let app = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
        let keys = [objc::ns_string("AXAnnouncementKey"), objc::ns_string("AXPriorityKey")];
        let vals = [objc::ns_string(&change.announce), msg!(Id; objc::class(c"NSNumber"), "numberWithInt:", 90i32 => i32)];
        let info: Id = msg!(Id; objc::class(c"NSDictionary"), "dictionaryWithObjects:forKeys:count:", vals.as_ptr() => *const Id, keys.as_ptr() => *const Id, 2usize => usize);
        unsafe { NSAccessibilityPostNotificationWithUserInfo(app, objc::ns_string("AXAnnouncementRequested"), info) };
    }
    if focus >= 0 && focus != last {
        post(element(focus), "AXFocusedUIElementChanged");
    }
}

/// The presses clients asked for, view px.
pub fn take_taps() -> Vec<(f32, f32)> {
    AX.with(|a| std::mem::take(&mut a.borrow_mut().taps))
}

/// The steps clients asked for: the node's key and +1 or -1.
pub fn take_steps() -> Vec<(u64, i32)> {
    AX.with(|a| std::mem::take(&mut a.borrow_mut().steps))
}

/// What a client reads of the main view's tree, through the methods VoiceOver calls: each
/// element's role, label and value as text, depth first (the probe's check).
pub fn describe() -> Vec<(String, String, String)> {
    let _pool = objc::Pool::new();
    let mut out = Vec::new();
    fn walk(e: Id, out: &mut Vec<(String, String, String)>) {
        let role = objc::string_of(msg!(Id; e, "accessibilityRole"));
        let label = objc::string_of(msg!(Id; e, "accessibilityLabel"));
        let v: Id = msg!(Id; e, "accessibilityValue");
        let value = if v.is_null() { String::new() } else if objc::is_kind(v, c"NSString") { objc::string_of(v) } else { objc::string_of(msg!(Id; v, "description")) };
        out.push((role, label, value));
        for k in objc::array_items(msg!(Id; e, "accessibilityChildren")) {
            walk(k, out);
        }
    }
    let view = appkit::native(ViewId::MAIN).1;
    if view.is_null() {
        return out;
    }
    for k in objc::array_items(msg!(Id; view, "accessibilityChildren")) {
        walk(k, &mut out);
    }
    out
}

/// Presses the first element whose label is `label`, as VoiceOver's VO-Space does (the
/// probe's check). False when there is none.
pub fn press(label: &str) -> bool {
    let _pool = objc::Pool::new();
    let n = AX.with(|a| a.borrow().nodes.iter().position(|n| n.label == label));
    let Some(i) = n else { return false };
    let e = element(i as i32);
    !e.is_null() && objc::is(msg!(Bool; e, "accessibilityPerformPress"))
}
