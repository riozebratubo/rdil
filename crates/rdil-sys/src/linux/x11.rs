//! Xlib, XInput 2.2 and XRandR (DIL's dil_dl_x11.h and the X side of
//! dil_desktop_x11.cpp), opened at run time.
//!
//! [`Connection`] is a safe surface over one X connection: every window, atom and
//! property is a number the server checks (a wrong one is an X error, which is logged
//! and nothing more), and what arrives comes as an [`Event`] with the unions read.
//!
//! The structs' sizes are asserted against the C headers' (tools/linux/x11-layout.c).

use super::dl::library;
use core::ffi::{CStr, c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};
use core::mem::{size_of, zeroed};
use core::ptr::{null, null_mut};
use std::ffi::CString;

type Raw = *mut c_void;
/// A window's, pixmap's, cursor's or colormap's number.
pub type Xid = c_ulong;
pub type Atom = c_ulong;

pub const NONE: Xid = 0;

// predefined atoms (Xatom.h)
pub const XA_ATOM: Atom = 4;
pub const XA_CARDINAL: Atom = 6;
pub const XA_STRING: Atom = 31;
pub const ANY_PROPERTY_TYPE: Atom = 0;

// event masks (X.h)
pub const KEY_PRESS_MASK: c_long = 1;
pub const KEY_RELEASE_MASK: c_long = 1 << 1;
pub const BUTTON_PRESS_MASK: c_long = 1 << 2;
pub const BUTTON_RELEASE_MASK: c_long = 1 << 3;
pub const ENTER_WINDOW_MASK: c_long = 1 << 4;
pub const LEAVE_WINDOW_MASK: c_long = 1 << 5;
pub const POINTER_MOTION_MASK: c_long = 1 << 6;
pub const EXPOSURE_MASK: c_long = 1 << 15;
pub const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;
pub const SUBSTRUCTURE_NOTIFY_MASK: c_long = 1 << 19;
pub const SUBSTRUCTURE_REDIRECT_MASK: c_long = 1 << 20;
pub const FOCUS_CHANGE_MASK: c_long = 1 << 21;
pub const PROPERTY_CHANGE_MASK: c_long = 1 << 22;

// button and modifier state bits
pub const BUTTON_MASKS: c_uint = (1 << 8) | (1 << 9) | (1 << 10);
pub const SHIFT_MASK: c_uint = 1;
pub const LOCK_MASK: c_uint = 1 << 1;
pub const CONTROL_MASK: c_uint = 1 << 2;
pub const MOD1_MASK: c_uint = 1 << 3;
pub const MOD2_MASK: c_uint = 1 << 4;

// NotifyMode
pub const NOTIFY_NORMAL: i32 = 0;
pub const NOTIFY_GRAB: i32 = 1;
pub const NOTIFY_UNGRAB: i32 = 2;

// XSizeHints flags
pub const US_POSITION: c_long = 1;
pub const US_SIZE: c_long = 2;
pub const P_SIZE: c_long = 8;
pub const P_MIN_SIZE: c_long = 16;
pub const P_MAX_SIZE: c_long = 32;
pub const P_WIN_GRAVITY: c_long = 512;
pub const STATIC_GRAVITY: c_int = 10;

const KEY_PRESS: c_int = 2;
const KEY_RELEASE: c_int = 3;
const BUTTON_PRESS: c_int = 4;
const BUTTON_RELEASE: c_int = 5;
const MOTION_NOTIFY: c_int = 6;
const ENTER_NOTIFY: c_int = 7;
const LEAVE_NOTIFY: c_int = 8;
const FOCUS_IN: c_int = 9;
const FOCUS_OUT: c_int = 10;
const EXPOSE: c_int = 12;
const MAP_NOTIFY: c_int = 19;
const CONFIGURE_NOTIFY: c_int = 22;
const PROPERTY_NOTIFY: c_int = 28;
const SELECTION_CLEAR: c_int = 29;
const SELECTION_REQUEST: c_int = 30;
const SELECTION_NOTIFY: c_int = 31;
const CLIENT_MESSAGE: c_int = 33;
const GENERIC_EVENT: c_int = 35;

// XInput2
const XI_ENTER: c_int = 7;
const XI_MOTION: c_int = 6;
const XI_TOUCH_BEGIN: c_int = 18;
const XI_TOUCH_UPDATE: c_int = 19;
const XI_TOUCH_END: c_int = 20;
const XI_ALL_MASTER_DEVICES: c_int = 1;
const XI_SCROLL_CLASS: c_int = 3;
const XI_SCROLL_TYPE_VERTICAL: c_int = 1;
const XI_POINTER_EMULATED: c_int = 1 << 16;
const XI_LAST_EVENT: usize = 32;

#[repr(C)]
#[derive(Clone, Copy)]
struct KeyEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    window: Xid,
    root: Xid,
    subwindow: Xid,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    /// the keycode, or the button
    detail: c_uint,
    same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MotionEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    window: Xid,
    root: Xid,
    subwindow: Xid,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    is_hint: c_char,
    same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CrossingEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    window: Xid,
    root: Xid,
    subwindow: Xid,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    mode: c_int,
    detail: c_int,
    same_screen: c_int,
    focus: c_int,
    state: c_uint,
}

/// XFocusChangeEvent and XExposeEvent share their head: window, then ints.
#[repr(C)]
#[derive(Clone, Copy)]
struct SmallEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    window: Xid,
    a: c_int,
    b: c_int,
    c: c_int,
    d: c_int,
    count: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ConfigureEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    event: Xid,
    window: Xid,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    border_width: c_int,
    above: Xid,
    override_redirect: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ClientEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    window: Xid,
    message_type: Atom,
    format: c_int,
    data: [c_long; 5],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PropertyEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    window: Xid,
    atom: Atom,
    time: c_ulong,
    state: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SelectionRequestEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    owner: Xid,
    requestor: Xid,
    selection: Atom,
    target: Atom,
    property: Atom,
    time: c_ulong,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SelectionEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    requestor: Xid,
    selection: Atom,
    target: Atom,
    property: Atom,
    time: c_ulong,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SelectionClearEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    window: Xid,
    selection: Atom,
    time: c_ulong,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GenericCookie {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    extension: c_int,
    evtype: c_int,
    cookie: c_uint,
    data: Raw,
}

#[repr(C)]
union XEvent {
    type_: c_int,
    key: KeyEvent,
    motion: MotionEvent,
    crossing: CrossingEvent,
    small: SmallEvent,
    configure: ConfigureEvent,
    client: ClientEvent,
    property: PropertyEvent,
    selection_request: SelectionRequestEvent,
    selection: SelectionEvent,
    selection_clear: SelectionClearEvent,
    cookie: GenericCookie,
    pad: [c_long; 24],
}

#[repr(C)]
struct SetWindowAttributes {
    background_pixmap: Xid,
    background_pixel: c_ulong,
    border_pixmap: Xid,
    border_pixel: c_ulong,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: c_int,
    event_mask: c_long,
    do_not_propagate_mask: c_long,
    override_redirect: c_int,
    colormap: Xid,
    cursor: Xid,
}

#[repr(C)]
struct VisualInfo {
    visual: Raw,
    visualid: c_ulong,
    screen: c_int,
    depth: c_int,
    class: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    colormap_size: c_int,
    bits_per_rgb: c_int,
}

#[repr(C)]
struct NormalHints {
    flags: c_long,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    min_width: c_int,
    min_height: c_int,
    max_width: c_int,
    max_height: c_int,
    width_inc: c_int,
    height_inc: c_int,
    min_aspect: [c_int; 2],
    max_aspect: [c_int; 2],
    base_width: c_int,
    base_height: c_int,
    win_gravity: c_int,
}

#[repr(C)]
struct ClassHint {
    res_name: *const c_char,
    res_class: *const c_char,
}

#[repr(C)]
struct Color {
    pixel: c_ulong,
    red: u16,
    green: u16,
    blue: u16,
    flags: c_char,
    pad: c_char,
}

#[repr(C)]
struct ErrorEvent {
    type_: c_int,
    display: Raw,
    resourceid: Xid,
    serial: c_ulong,
    error_code: c_uchar,
    request_code: c_uchar,
    minor_code: c_uchar,
}

#[repr(C)]
struct XiEventMask {
    deviceid: c_int,
    mask_len: c_int,
    mask: *mut c_uchar,
}

#[repr(C)]
struct XiDeviceInfo {
    deviceid: c_int,
    name: *mut c_char,
    use_: c_int,
    attachment: c_int,
    enabled: c_int,
    num_classes: c_int,
    classes: *mut *mut XiScrollClass,
}

/// XIScrollClassInfo; its head (type, sourceid) is every class's.
#[repr(C)]
struct XiScrollClass {
    type_: c_int,
    sourceid: c_int,
    number: c_int,
    scroll_type: c_int,
    increment: f64,
    flags: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XiButtonState {
    mask_len: c_int,
    mask: *const c_uchar,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XiValuatorState {
    mask_len: c_int,
    mask: *const c_uchar,
    values: *const f64,
}

/// XIDeviceEvent up to its valuators (the modifiers and group after them are unused).
#[repr(C)]
struct XiDeviceEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    extension: c_int,
    evtype: c_int,
    time: c_ulong,
    deviceid: c_int,
    sourceid: c_int,
    detail: c_int,
    root: Xid,
    event: Xid,
    child: Xid,
    root_x: f64,
    root_y: f64,
    event_x: f64,
    event_y: f64,
    flags: c_int,
    buttons: XiButtonState,
    valuators: XiValuatorState,
}

/// XIEnterEvent up to where the pointer is.
#[repr(C)]
struct XiEnterEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: Raw,
    extension: c_int,
    evtype: c_int,
    time: c_ulong,
    deviceid: c_int,
    sourceid: c_int,
    detail: c_int,
    root: Xid,
    event: Xid,
    child: Xid,
    root_x: f64,
    root_y: f64,
    event_x: f64,
    event_y: f64,
}

#[repr(C)]
struct ScreenResources {
    timestamp: c_ulong,
    config_timestamp: c_ulong,
    ncrtc: c_int,
    crtcs: *mut Xid,
    noutput: c_int,
    outputs: *mut Xid,
    nmode: c_int,
    modes: *mut ModeInfo,
}

#[repr(C)]
struct ModeInfo {
    id: Xid,
    width: c_uint,
    height: c_uint,
    dot_clock: c_ulong,
    h_sync_start: c_uint,
    h_sync_end: c_uint,
    h_total: c_uint,
    h_skew: c_uint,
    v_sync_start: c_uint,
    v_sync_end: c_uint,
    v_total: c_uint,
    name: *mut c_char,
    name_length: c_uint,
    mode_flags: c_ulong,
}

#[repr(C)]
struct OutputInfo {
    timestamp: c_ulong,
    crtc: Xid,
    name: *const c_char,
    name_len: c_int,
    mm_width: c_ulong,
    mm_height: c_ulong,
    connection: u16,
    subpixel_order: u16,
    ncrtc: c_int,
    crtcs: *mut Xid,
    nclone: c_int,
    clones: *mut Xid,
    nmode: c_int,
    npreferred: c_int,
    modes: *mut Xid,
}

#[repr(C)]
struct CrtcInfo {
    timestamp: c_ulong,
    x: c_int,
    y: c_int,
    width: c_uint,
    height: c_uint,
    mode: Xid,
    rotation: u16,
    noutput: c_int,
    outputs: *mut Xid,
    rotations: u16,
    npossible: c_int,
    possible: *mut Xid,
}

const _: () = assert!(size_of::<XEvent>() == 192);
const _: () = assert!(size_of::<KeyEvent>() == 96 && size_of::<MotionEvent>() == 96 && size_of::<CrossingEvent>() == 104);
const _: () = assert!(size_of::<ConfigureEvent>() == 88 && size_of::<ClientEvent>() == 96 && size_of::<PropertyEvent>() == 64);
const _: () = assert!(size_of::<SelectionRequestEvent>() == 80 && size_of::<SelectionEvent>() == 72 && size_of::<SelectionClearEvent>() == 56);
const _: () = assert!(size_of::<GenericCookie>() == 56 && size_of::<SetWindowAttributes>() == 112 && size_of::<VisualInfo>() == 64);
const _: () = assert!(size_of::<NormalHints>() == 80 && size_of::<ErrorEvent>() == 40 && size_of::<Color>() == 16);
const _: () = assert!(size_of::<XiEventMask>() == 16 && size_of::<XiDeviceInfo>() == 40 && size_of::<XiScrollClass>() == 32);
const _: () = assert!(core::mem::offset_of!(XiDeviceEvent, valuators) == 144 && core::mem::offset_of!(XiEnterEvent, event_x) == 104);
const _: () = assert!(size_of::<ScreenResources>() == 64 && size_of::<OutputInfo>() == 96 && size_of::<CrtcInfo>() == 64);

type ErrorHandler = unsafe extern "C" fn(Raw, *mut ErrorEvent) -> c_int;
type IoErrorHandler = unsafe extern "C" fn(Raw) -> c_int;

unsafe extern "C" {
    /// The C library's: the process ends with nothing more run.
    safe fn _exit(status: c_int) -> !;
}

/// The server went away. Xlib would call exit(), which runs this thread's destructors from
/// inside an Xlib call: they find their thread-locals gone and abort.
unsafe extern "C" fn on_io_error(_dpy: Raw) -> c_int {
    eprintln!("I/x11: the connection to the X server is gone");
    _exit(1)
}

library! {
    struct Xlib = ["libX11.so.6"] {
        fn XOpenDisplay(*const c_char) -> Raw;
        fn XCloseDisplay(Raw) -> c_int;
        fn XConnectionNumber(Raw) -> c_int;
        fn XPending(Raw) -> c_int;
        fn XNextEvent(Raw, *mut XEvent) -> c_int;
        fn XFlush(Raw) -> c_int;
        fn XFree(Raw) -> c_int;
        fn XSetErrorHandler(Option<ErrorHandler>) -> Raw;
        fn XSetIOErrorHandler(Option<IoErrorHandler>) -> Raw;
        fn XDefaultScreen(Raw) -> c_int;
        fn XRootWindow(Raw, c_int) -> Xid;
        fn XInternAtom(Raw, *const c_char, c_int) -> Atom;
        fn XGetAtomName(Raw, Atom) -> *mut c_char;
        fn XResourceManagerString(Raw) -> *const c_char;
        fn XGetVisualInfo(Raw, c_long, *mut VisualInfo, *mut c_int) -> *mut VisualInfo;
        fn XCreateColormap(Raw, Xid, Raw, c_int) -> Xid;
        fn XFreeColormap(Raw, Xid) -> c_int;
        fn XCreateWindow(Raw, Xid, c_int, c_int, c_uint, c_uint, c_uint, c_int, c_uint, Raw, c_ulong, *mut SetWindowAttributes) -> Xid;
        fn XDestroyWindow(Raw, Xid) -> c_int;
        fn XMapWindow(Raw, Xid) -> c_int;
        fn XMapRaised(Raw, Xid) -> c_int;
        fn XUnmapWindow(Raw, Xid) -> c_int;
        fn XMoveWindow(Raw, Xid, c_int, c_int) -> c_int;
        fn XResizeWindow(Raw, Xid, c_uint, c_uint) -> c_int;
        fn XMoveResizeWindow(Raw, Xid, c_int, c_int, c_uint, c_uint) -> c_int;
        fn XRaiseWindow(Raw, Xid) -> c_int;
        fn XIconifyWindow(Raw, Xid, c_int) -> c_int;
        fn XSetWMProtocols(Raw, Xid, *mut Atom, c_int) -> c_int;
        fn XSetWMNormalHints(Raw, Xid, *mut NormalHints) -> c_int;
        fn XSetClassHint(Raw, Xid, *mut ClassHint) -> c_int;
        fn XSetTransientForHint(Raw, Xid, Xid) -> c_int;
        fn XChangeProperty(Raw, Xid, Atom, Atom, c_int, c_int, *const c_uchar, c_int) -> c_int;
        fn XDeleteProperty(Raw, Xid, Atom) -> c_int;
        fn XGetWindowProperty(Raw, Xid, Atom, c_long, c_long, c_int, Atom, *mut Atom, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut c_uchar) -> c_int;
        fn XSendEvent(Raw, Xid, c_int, c_long, *mut XEvent) -> c_int;
        fn XSelectInput(Raw, Xid, c_long) -> c_int;
        fn XSetSelectionOwner(Raw, Atom, Xid, c_ulong) -> c_int;
        fn XGetSelectionOwner(Raw, Atom) -> Xid;
        fn XConvertSelection(Raw, Atom, Atom, Atom, Xid, c_ulong) -> c_int;
        fn XTranslateCoordinates(Raw, Xid, Xid, c_int, c_int, *mut c_int, *mut c_int, *mut Xid) -> c_int;
        fn XGetGeometry(Raw, Xid, *mut Xid, *mut c_int, *mut c_int, *mut c_uint, *mut c_uint, *mut c_uint, *mut c_uint) -> c_int;
        fn XQueryPointer(Raw, Xid, *mut Xid, *mut Xid, *mut c_int, *mut c_int, *mut c_int, *mut c_int, *mut c_uint) -> c_int;
        fn XGrabPointer(Raw, Xid, c_int, c_uint, c_int, c_int, Xid, Xid, c_ulong) -> c_int;
        fn XUngrabPointer(Raw, c_ulong) -> c_int;
        fn XGrabKeyboard(Raw, Xid, c_int, c_int, c_int, c_ulong) -> c_int;
        fn XUngrabKeyboard(Raw, c_ulong) -> c_int;
        fn XKeysymToKeycode(Raw, c_ulong) -> c_uchar;
        fn XCreateFontCursor(Raw, c_uint) -> Xid;
        fn XDefineCursor(Raw, Xid, Xid) -> c_int;
        fn XCreateBitmapFromData(Raw, Xid, *const c_char, c_uint, c_uint) -> Xid;
        fn XCreatePixmapCursor(Raw, Xid, Xid, *mut Color, *mut Color, c_uint, c_uint) -> Xid;
        fn XFreePixmap(Raw, Xid) -> c_int;
        fn XMaxRequestSize(Raw) -> c_long;
        fn XExtendedMaxRequestSize(Raw) -> c_long;
        fn XQueryExtension(Raw, *const c_char, *mut c_int, *mut c_int, *mut c_int) -> c_int;
        fn XGetEventData(Raw, *mut GenericCookie) -> c_int;
        fn XFreeEventData(Raw, *mut GenericCookie);
        fn XkbSetDetectableAutoRepeat(Raw, c_int, *mut c_int) -> c_int;
    }
}

library! {
    struct XlibXcb = ["libX11-xcb.so.1"] {
        fn XGetXCBConnection(Raw) -> Raw;
    }
}

library! {
    struct Xi = ["libXi.so.6"] {
        fn XIQueryVersion(Raw, *mut c_int, *mut c_int) -> c_int;
        fn XIQueryDevice(Raw, c_int, *mut c_int) -> *mut XiDeviceInfo;
        fn XIFreeDeviceInfo(*mut XiDeviceInfo);
        fn XISelectEvents(Raw, Xid, *mut XiEventMask, c_int) -> c_int;
    }
}

library! {
    struct Xrandr = ["libXrandr.so.2"] {
        fn XRRQueryExtension(Raw, *mut c_int, *mut c_int) -> c_int;
        fn XRRSelectInput(Raw, Xid, c_int);
        fn XRRGetScreenResourcesCurrent(Raw, Xid) -> *mut ScreenResources;
        fn XRRFreeScreenResources(*mut ScreenResources);
        fn XRRGetOutputInfo(Raw, *mut ScreenResources, Xid) -> *mut OutputInfo;
        fn XRRFreeOutputInfo(*mut OutputInfo);
        fn XRRGetCrtcInfo(Raw, *mut ScreenResources, Xid) -> *mut CrtcInfo;
        fn XRRFreeCrtcInfo(*mut CrtcInfo);
        fn XRRGetOutputPrimary(Raw, Xid) -> Xid;
        fn XRRGetOutputProperty(Raw, Xid, Atom, c_long, c_long, c_int, c_int, Atom, *mut Atom, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut c_uchar) -> c_int;
    }
}

/// What a property holds: format 8 as bytes, formats 16 and 32 as numbers (atoms,
/// cardinals).
#[derive(Clone, Debug)]
pub enum PropData {
    Bytes(Vec<u8>),
    Longs(Vec<c_ulong>),
}

#[derive(Clone, Debug)]
pub struct Property {
    pub type_: Atom,
    pub data: PropData,
}

impl Property {
    pub fn bytes(self) -> Vec<u8> {
        match self.data {
            PropData::Bytes(b) => b,
            PropData::Longs(_) => Vec::new(),
        }
    }

    pub fn longs(self) -> Vec<c_ulong> {
        match self.data {
            PropData::Longs(l) => l,
            PropData::Bytes(_) => Vec::new(),
        }
    }
}

/// What a window's size hints say, px.
#[derive(Clone, Copy, Debug, Default)]
pub struct SizeHints {
    pub flags: c_long,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub min: (i32, i32),
    pub max: (i32, i32),
    pub gravity: i32,
}

/// A smooth-scrolling valuator of a pointer: a delta of `increment` is one wheel notch.
#[derive(Clone, Copy, Debug)]
pub struct ScrollAxis {
    pub device: i32,
    pub number: i32,
    pub vertical: bool,
    pub increment: f64,
}

/// A connected XRandR output with a CRTC, X px.
#[derive(Clone, Debug)]
pub struct Output {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub mm_width: u64,
    pub edid: Vec<u8>,
    pub primary: bool,
    /// the mode's refresh rate, 0 when it does not say
    pub refresh_hz: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Begin,
    Update,
    End,
}

/// What arrived.
#[derive(Clone, Debug)]
pub enum Event {
    Configure { window: Xid, w: i32, h: i32, synthetic: bool },
    Expose { window: Xid },
    ClientMessage { window: Xid, message_type: Atom, data: [c_long; 5] },
    /// `new_value`, else deleted
    Property { window: Xid, atom: Atom, new_value: bool },
    Focus { window: Xid, focused: bool, mode: i32 },
    Map { window: Xid },
    Key { window: Xid, down: bool, keycode: u32, state: u32, time: c_ulong },
    Button { window: Xid, down: bool, button: u32, x: i32, y: i32, x_root: i32, y_root: i32, state: u32, time: c_ulong },
    Motion { window: Xid, x: i32, y: i32, x_root: i32, y_root: i32, time: c_ulong },
    Enter { window: Xid, x: i32, y: i32 },
    Leave { window: Xid, mode: i32 },
    SelectionRequest { requestor: Xid, selection: Atom, target: Atom, property: Atom, time: c_ulong },
    SelectionClear { selection: Atom },
    SelectionNotify { selection: Atom, property: Atom },
    /// XInput2: the pointer, with the scroll valuators that moved (device, number,
    /// value); `emulated` when it is a touch's
    XiMotion { window: Xid, device: i32, x: f64, y: f64, emulated: bool, valuators: Vec<(i32, f64)> },
    XiEnter { window: Xid, x: f64, y: f64 },
    XiTouch { window: Xid, touch: Touch, id: i32, x: f64, y: f64 },
    /// RandR: the screens changed
    Screens,
}

unsafe extern "C" fn on_error(_dpy: Raw, e: *mut ErrorEvent) -> c_int {
    // SAFETY: Xlib hands the handler the error it got.
    let e = unsafe { &*e };
    eprintln!("I/x11: X error {} (request {}.{})", e.error_code, e.request_code, e.minor_code);
    0
}

/// One X connection.
#[derive(Debug)]
pub struct Connection {
    x: &'static Xlib,
    dpy: Raw,
    screen: c_int,
    root: Xid,
    xi: Option<&'static Xi>,
    xi_opcode: c_int,
    rr: Option<&'static Xrandr>,
    rr_event: c_int,
}

fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', " ")).unwrap_or_default()
}

impl Connection {
    /// $DISPLAY. None without libX11 or a server.
    pub fn open() -> Option<Connection> {
        let x = Xlib::get()?;
        // Keep Xlib quiet about errors it would otherwise end the process on (a window
        // destroyed under us).
        // SAFETY: a handler with Xlib's signature, for the life of the process.
        unsafe { (x.XSetErrorHandler)(Some(on_error)) };
        // SAFETY: as above.
        unsafe { (x.XSetIOErrorHandler)(Some(on_io_error)) };
        // SAFETY: null is $DISPLAY.
        let dpy = unsafe { (x.XOpenDisplay)(null()) };
        if dpy.is_null() {
            return None;
        }
        // SAFETY: the connection just opened.
        let screen = unsafe { (x.XDefaultScreen)(dpy) };
        // SAFETY: as above.
        let root = unsafe { (x.XRootWindow)(dpy, screen) };
        Some(Connection { x, dpy, screen, root, xi: None, xi_opcode: -1, rr: None, rr_event: -1 })
    }

    /// The Display*, for EGL and Vulkan.
    pub fn display_ptr(&self) -> *mut c_void {
        self.dpy
    }

    /// The xcb_connection_t under it, for xkbcommon-x11; null without libX11-xcb.
    pub fn xcb(&self) -> *mut c_void {
        // SAFETY: our live connection.
        XlibXcb::get().map_or(null_mut(), |l| unsafe { (l.XGetXCBConnection)(self.dpy) })
    }

    pub fn root(&self) -> Xid {
        self.root
    }

    pub fn fd(&self) -> i32 {
        // SAFETY: our live connection, here and in every method below.
        unsafe { (self.x.XConnectionNumber)(self.dpy) }
    }

    pub fn pending(&self) -> bool {
        // SAFETY: as above.
        unsafe { (self.x.XPending)(self.dpy) > 0 }
    }

    pub fn flush(&self) {
        // SAFETY: as above.
        unsafe { (self.x.XFlush)(self.dpy) };
    }

    pub fn atom(&self, name: &str) -> Atom {
        let n = cstring(name);
        // SAFETY: a NUL-terminated name.
        unsafe { (self.x.XInternAtom)(self.dpy, n.as_ptr(), 0) }
    }

    pub fn atom_name(&self, a: Atom) -> Option<String> {
        if a == NONE {
            return None;
        }
        // SAFETY: an atom; the name is ours to free.
        let p = unsafe { (self.x.XGetAtomName)(self.dpy, a) };
        if p.is_null() {
            return None;
        }
        // SAFETY: Xlib's NUL-terminated string.
        let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        // SAFETY: Xlib's allocation.
        unsafe { (self.x.XFree)(p.cast()) };
        Some(s)
    }

    /// The server's resource database, as text.
    pub fn resources(&self) -> String {
        // SAFETY: the connection's own string, or null.
        let p = unsafe { (self.x.XResourceManagerString)(self.dpy) };
        if p.is_null() {
            return String::new();
        }
        // SAFETY: NUL-terminated, Xlib's for the connection's life.
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }

    // ---- windows ----

    fn visual(&self, id: u32) -> Option<(Raw, c_int)> {
        // SAFETY: a zeroed template, of which only the id is read.
        let mut t: VisualInfo = unsafe { zeroed() };
        t.visualid = c_ulong::from(id);
        let mut n = 0;
        const VISUAL_ID_MASK: c_long = 1;
        // SAFETY: a template and a count to write.
        let v = unsafe { (self.x.XGetVisualInfo)(self.dpy, VISUAL_ID_MASK, &mut t, &mut n) };
        if v.is_null() {
            return None;
        }
        // SAFETY: at least one when not null (n of them).
        let got = (n > 0).then(|| unsafe { ((*v).visual, (*v).depth) });
        // SAFETY: Xlib's allocation.
        unsafe { (self.x.XFree)(v.cast()) };
        got
    }

    /// A colormap of the visual `visual_id` (EGL's config's).
    pub fn create_colormap(&self, visual_id: u32) -> Xid {
        let Some((visual, _)) = self.visual(visual_id) else { return NONE };
        // SAFETY: the server's own visual; AllocNone.
        unsafe { (self.x.XCreateColormap)(self.dpy, self.root, visual, 0) }
    }

    pub fn free_colormap(&self, c: Xid) {
        // SAFETY: as above.
        unsafe { (self.x.XFreeColormap)(self.dpy, c) };
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_window(&self, x: i32, y: i32, w: i32, h: i32, visual_id: u32, colormap: Xid, event_mask: c_long, override_redirect: bool) -> Option<Xid> {
        let (visual, depth) = self.visual(visual_id)?;
        const CW_BORDER_PIXEL: c_ulong = 1 << 3;
        const CW_OVERRIDE_REDIRECT: c_ulong = 1 << 9;
        const CW_EVENT_MASK: c_ulong = 1 << 11;
        const CW_COLORMAP: c_ulong = 1 << 13;
        // SAFETY: all zeroes is a valid XSetWindowAttributes.
        let mut a: SetWindowAttributes = unsafe { zeroed() };
        a.colormap = colormap;
        a.event_mask = event_mask;
        a.override_redirect = c_int::from(override_redirect);
        let mask = CW_COLORMAP | CW_BORDER_PIXEL | CW_EVENT_MASK | if override_redirect { CW_OVERRIDE_REDIRECT } else { 0 };
        const INPUT_OUTPUT: c_uint = 1;
        // SAFETY: the server's visual and depth, and the attributes named by the mask.
        let win = unsafe { (self.x.XCreateWindow)(self.dpy, self.root, x, y, w.max(1) as c_uint, h.max(1) as c_uint, 0, depth, INPUT_OUTPUT, visual, mask, &mut a) };
        (win != NONE).then_some(win)
    }

    pub fn destroy_window(&self, w: Xid) {
        // SAFETY: as above.
        unsafe { (self.x.XDestroyWindow)(self.dpy, w) };
    }

    pub fn map(&self, w: Xid, raised: bool) {
        // SAFETY: as above.
        unsafe { if raised { (self.x.XMapRaised)(self.dpy, w) } else { (self.x.XMapWindow)(self.dpy, w) } };
    }

    pub fn unmap(&self, w: Xid) {
        // SAFETY: as above.
        unsafe { (self.x.XUnmapWindow)(self.dpy, w) };
    }

    pub fn move_window(&self, w: Xid, x: i32, y: i32) {
        // SAFETY: as above.
        unsafe { (self.x.XMoveWindow)(self.dpy, w, x, y) };
    }

    pub fn resize(&self, w: Xid, width: i32, height: i32) {
        // SAFETY: as above.
        unsafe { (self.x.XResizeWindow)(self.dpy, w, width.max(1) as c_uint, height.max(1) as c_uint) };
    }

    pub fn move_resize(&self, w: Xid, x: i32, y: i32, width: i32, height: i32) {
        // SAFETY: as above.
        unsafe { (self.x.XMoveResizeWindow)(self.dpy, w, x, y, width.max(1) as c_uint, height.max(1) as c_uint) };
    }

    pub fn raise(&self, w: Xid) {
        // SAFETY: as above.
        unsafe { (self.x.XRaiseWindow)(self.dpy, w) };
    }

    pub fn iconify(&self, w: Xid) {
        // SAFETY: as above.
        unsafe { (self.x.XIconifyWindow)(self.dpy, w, self.screen) };
    }

    pub fn set_wm_protocols(&self, w: Xid, atoms: &[Atom]) {
        let mut a = atoms.to_vec();
        // SAFETY: a slice of atoms and its length.
        unsafe { (self.x.XSetWMProtocols)(self.dpy, w, a.as_mut_ptr(), a.len() as c_int) };
    }

    pub fn set_normal_hints(&self, w: Xid, h: &SizeHints) {
        // SAFETY: all zeroes is a valid XSizeHints.
        let mut n: NormalHints = unsafe { zeroed() };
        n.flags = h.flags;
        (n.x, n.y, n.width, n.height) = (h.x, h.y, h.width, h.height);
        (n.min_width, n.min_height) = h.min;
        (n.max_width, n.max_height) = h.max;
        n.win_gravity = h.gravity;
        // SAFETY: the hints of ours.
        unsafe { (self.x.XSetWMNormalHints)(self.dpy, w, &mut n) };
    }

    pub fn set_class(&self, w: Xid, name: &str) {
        let n = cstring(name);
        let mut h = ClassHint { res_name: n.as_ptr(), res_class: n.as_ptr() };
        // SAFETY: two NUL-terminated strings, read during the call.
        unsafe { (self.x.XSetClassHint)(self.dpy, w, &mut h) };
    }

    pub fn set_transient_for(&self, w: Xid, owner: Xid) {
        // SAFETY: as above.
        unsafe { (self.x.XSetTransientForHint)(self.dpy, w, owner) };
    }

    // ---- properties ----

    /// A format-8 property.
    pub fn set_property_bytes(&self, w: Xid, prop: Atom, type_: Atom, data: &[u8]) {
        // SAFETY: the slice and its length.
        unsafe { (self.x.XChangeProperty)(self.dpy, w, prop, type_, 8, 0, data.as_ptr(), data.len() as c_int) };
    }

    /// A format-32 property (Xlib takes longs).
    pub fn set_property_longs(&self, w: Xid, prop: Atom, type_: Atom, data: &[c_ulong]) {
        // SAFETY: the slice and its length.
        unsafe { (self.x.XChangeProperty)(self.dpy, w, prop, type_, 32, 0, data.as_ptr().cast(), data.len() as c_int) };
    }

    pub fn delete_property(&self, w: Xid, prop: Atom) {
        // SAFETY: as above.
        unsafe { (self.x.XDeleteProperty)(self.dpy, w, prop) };
    }

    /// Up to `max` 32-bit units of a property, deleted after when asked; None when the
    /// window has none of that name (or type).
    pub fn property(&self, w: Xid, prop: Atom, type_: Atom, max: i64, delete: bool) -> Option<Property> {
        let (mut got_type, mut format, mut n, mut left, mut data) = (0, 0, 0, 0, null_mut());
        // SAFETY: five values of ours to write; the data is ours to free.
        let r = unsafe { (self.x.XGetWindowProperty)(self.dpy, w, prop, 0, max as c_long, c_int::from(delete), type_, &mut got_type, &mut format, &mut n, &mut left, &mut data) };
        if r != 0 || data.is_null() {
            return None;
        }
        let n = n as usize;
        let out = match format {
            // SAFETY: n items of the format's C type: char, short, long.
            8 => Some(PropData::Bytes(unsafe { core::slice::from_raw_parts(data, n) }.to_vec())),
            // SAFETY: as above.
            16 => Some(PropData::Longs(unsafe { core::slice::from_raw_parts(data.cast::<u16>(), n) }.iter().map(|&v| c_ulong::from(v)).collect())),
            // SAFETY: as above.
            32 => Some(PropData::Longs(unsafe { core::slice::from_raw_parts(data.cast::<c_ulong>(), n) }.to_vec())),
            _ => None,
        };
        // SAFETY: Xlib's allocation.
        unsafe { (self.x.XFree)(data.cast()) };
        out.map(|data| Property { type_: got_type, data })
    }

    // ---- messages and selections ----

    /// A ClientMessage of format 32 about `window`, sent to `dest`.
    pub fn send_client_message(&self, dest: Xid, window: Xid, message_type: Atom, data: [c_long; 5], mask: c_long) {
        let mut e = XEvent { pad: [0; 24] };
        e.client = ClientEvent { type_: CLIENT_MESSAGE, serial: 0, send_event: 1, display: self.dpy, window, message_type, format: 32, data };
        // SAFETY: a whole event of ours.
        unsafe { (self.x.XSendEvent)(self.dpy, dest, 0, mask, &mut e) };
        self.flush();
    }

    /// The answer to a SelectionRequest: `property` NONE refuses it.
    pub fn send_selection_notify(&self, requestor: Xid, selection: Atom, target: Atom, property: Atom, time: c_ulong) {
        let mut e = XEvent { pad: [0; 24] };
        e.selection = SelectionEvent { type_: SELECTION_NOTIFY, serial: 0, send_event: 1, display: self.dpy, requestor, selection, target, property, time };
        // SAFETY: a whole event of ours.
        unsafe { (self.x.XSendEvent)(self.dpy, requestor, 0, 0, &mut e) };
        self.flush();
    }

    pub fn select_input(&self, w: Xid, mask: c_long) {
        // SAFETY: as above.
        unsafe { (self.x.XSelectInput)(self.dpy, w, mask) };
    }

    pub fn set_selection_owner(&self, selection: Atom, owner: Xid, time: c_ulong) {
        // SAFETY: as above.
        unsafe { (self.x.XSetSelectionOwner)(self.dpy, selection, owner, time) };
    }

    pub fn selection_owner(&self, selection: Atom) -> Xid {
        // SAFETY: as above.
        unsafe { (self.x.XGetSelectionOwner)(self.dpy, selection) }
    }

    pub fn convert_selection(&self, selection: Atom, target: Atom, property: Atom, requestor: Xid, time: c_ulong) {
        // SAFETY: as above.
        unsafe { (self.x.XConvertSelection)(self.dpy, selection, target, property, requestor, time) };
    }

    /// The most bytes one property change may carry.
    pub fn max_request_bytes(&self) -> usize {
        // SAFETY: as above.
        let mut units = unsafe { (self.x.XExtendedMaxRequestSize)(self.dpy) };
        if units <= 0 {
            // SAFETY: as above.
            units = unsafe { (self.x.XMaxRequestSize)(self.dpy) };
        }
        if units > 0 { units as usize * 4 } else { 65536 }
    }

    // ---- where things are ----

    /// (x, y) of `src` in `dst`, and the child of `dst` there.
    pub fn translate(&self, src: Xid, dst: Xid, x: i32, y: i32) -> Option<(i32, i32, Xid)> {
        let (mut ox, mut oy, mut child) = (0, 0, NONE);
        // SAFETY: three values of ours to write.
        let ok = unsafe { (self.x.XTranslateCoordinates)(self.dpy, src, dst, x, y, &mut ox, &mut oy, &mut child) };
        (ok != 0).then_some((ox, oy, child))
    }

    /// A window's size.
    pub fn size_of_window(&self, w: Xid) -> Option<(i32, i32)> {
        let (mut root, mut x, mut y, mut ww, mut wh, mut bw, mut depth) = (NONE, 0, 0, 0, 0, 0, 0);
        // SAFETY: seven values of ours to write.
        let ok = unsafe { (self.x.XGetGeometry)(self.dpy, w, &mut root, &mut x, &mut y, &mut ww, &mut wh, &mut bw, &mut depth) };
        (ok != 0).then_some((ww as i32, wh as i32))
    }

    /// Where the pointer is on the root, and the button and modifier state.
    pub fn query_pointer(&self) -> Option<(i32, i32, u32)> {
        let (mut r, mut c, mut rx, mut ry, mut wx, mut wy, mut mask) = (NONE, NONE, 0, 0, 0, 0, 0);
        // SAFETY: seven values of ours to write.
        let ok = unsafe { (self.x.XQueryPointer)(self.dpy, self.root, &mut r, &mut c, &mut rx, &mut ry, &mut wx, &mut wy, &mut mask) };
        (ok != 0).then_some((rx, ry, mask))
    }

    /// The pointer and keyboard grabbed on `w`; false when the pointer is not to be had.
    pub fn grab(&self, w: Xid) -> bool {
        let mask = (BUTTON_PRESS_MASK | BUTTON_RELEASE_MASK | POINTER_MOTION_MASK) as c_uint;
        // SAFETY: GrabModeAsync, no confine window or cursor, CurrentTime.
        if unsafe { (self.x.XGrabPointer)(self.dpy, w, 0, mask, 1, 1, NONE, NONE, 0) } != 0 {
            return false;
        }
        // SAFETY: as above.
        unsafe { (self.x.XGrabKeyboard)(self.dpy, w, 0, 1, 1, 0) };
        true
    }

    pub fn ungrab(&self) {
        // SAFETY: CurrentTime.
        unsafe {
            (self.x.XUngrabPointer)(self.dpy, 0);
            (self.x.XUngrabKeyboard)(self.dpy, 0);
        }
    }

    pub fn keycode_of(&self, keysym: u32) -> u32 {
        // SAFETY: as above.
        u32::from(unsafe { (self.x.XKeysymToKeycode)(self.dpy, c_ulong::from(keysym)) })
    }

    /// The server sends one release per key held down, not one per repeat.
    pub fn detectable_auto_repeat(&self) {
        let mut supported = 0;
        // SAFETY: one value of ours to write.
        unsafe { (self.x.XkbSetDetectableAutoRepeat)(self.dpy, 1, &mut supported) };
    }

    // ---- cursors ----

    /// A cursor of the core cursor font (libXcursor shows the theme's).
    pub fn font_cursor(&self, glyph: u32) -> Xid {
        // SAFETY: as above.
        unsafe { (self.x.XCreateFontCursor)(self.dpy, glyph) }
    }

    pub fn blank_cursor(&self) -> Xid {
        let none: c_char = 0;
        // SAFETY: one byte of bitmap for 1 x 1.
        let px = unsafe { (self.x.XCreateBitmapFromData)(self.dpy, self.root, &none, 1, 1) };
        // SAFETY: all zeroes is a valid XColor.
        let mut col: Color = unsafe { zeroed() };
        let p = &raw mut col;
        // SAFETY: the pixmap just made, and a colour of ours read twice.
        let c = unsafe { (self.x.XCreatePixmapCursor)(self.dpy, px, px, p, p, 0, 0) };
        // SAFETY: as above.
        unsafe { (self.x.XFreePixmap)(self.dpy, px) };
        c
    }

    /// NONE: the parent's (the arrow).
    pub fn define_cursor(&self, w: Xid, cursor: Xid) {
        // SAFETY: as above.
        unsafe { (self.x.XDefineCursor)(self.dpy, w, cursor) };
    }

    // ---- XInput 2.2 ----

    /// XInput 2.2 asked for; the scroll valuators of the master pointers. None without it.
    pub fn xi_setup(&mut self) -> Option<Vec<ScrollAxis>> {
        let xi = Xi::get()?;
        let (mut op, mut ev, mut err) = (0, 0, 0);
        // SAFETY: a name and three values of ours to write.
        if unsafe { (self.x.XQueryExtension)(self.dpy, c"XInputExtension".as_ptr(), &mut op, &mut ev, &mut err) } == 0 {
            return None;
        }
        let (mut major, mut minor) = (2, 2);
        // SAFETY: two values of ours, read and written.
        if unsafe { (xi.XIQueryVersion)(self.dpy, &mut major, &mut minor) } != 0 || major < 2 || (major == 2 && minor < 2) {
            return None;
        }
        self.xi = Some(xi);
        self.xi_opcode = op;
        let mut n = 0;
        let mut axes = Vec::new();
        // SAFETY: a count to write.
        let info = unsafe { (xi.XIQueryDevice)(self.dpy, XI_ALL_MASTER_DEVICES, &mut n) };
        if info.is_null() {
            return Some(axes);
        }
        // SAFETY: n device infos.
        for d in unsafe { core::slice::from_raw_parts(info, n.max(0) as usize) } {
            if d.classes.is_null() {
                continue;
            }
            // SAFETY: num_classes class pointers.
            for &c in unsafe { core::slice::from_raw_parts(d.classes, d.num_classes.max(0) as usize) } {
                // SAFETY: every class starts with its type; a scroll class is this long.
                if unsafe { (*c).type_ } == XI_SCROLL_CLASS {
                    // SAFETY: as above.
                    let s = unsafe { &*c };
                    axes.push(ScrollAxis { device: d.deviceid, number: s.number, vertical: s.scroll_type == XI_SCROLL_TYPE_VERTICAL, increment: if s.increment != 0.0 { s.increment } else { 1.0 } });
                }
            }
        }
        // SAFETY: XInput's allocation.
        unsafe { (xi.XIFreeDeviceInfo)(info) };
        Some(axes)
    }

    /// Touch and Enter on `w` as XInput2 events, and the motion too when `motion` (for the
    /// scroll valuators): the server then sends those instead of the core ones.
    pub fn xi_select(&self, w: Xid, motion: bool) {
        let Some(xi) = self.xi else { return };
        let mut bits = [0u8; XI_LAST_EVENT / 8 + 1];
        let mut set = |e: c_int| bits[e as usize >> 3] |= 1 << (e & 7);
        if motion {
            set(XI_MOTION);
        }
        set(XI_TOUCH_BEGIN);
        set(XI_TOUCH_UPDATE);
        set(XI_TOUCH_END);
        set(XI_ENTER);
        let mut mask = XiEventMask { deviceid: XI_ALL_MASTER_DEVICES, mask_len: bits.len() as c_int, mask: bits.as_mut_ptr() };
        // SAFETY: one mask over our bits.
        unsafe { (xi.XISelectEvents)(self.dpy, w, &mut mask, 1) };
    }

    // ---- RandR ----

    /// Told of screen changes (an [`Event::Screens`]). False without XRandR.
    pub fn randr_setup(&mut self) -> bool {
        let Some(rr) = Xrandr::get() else { return false };
        let (mut ev, mut err) = (0, 0);
        // SAFETY: two values of ours to write.
        if unsafe { (rr.XRRQueryExtension)(self.dpy, &mut ev, &mut err) } == 0 {
            return false;
        }
        self.rr = Some(rr);
        self.rr_event = ev; // + RRScreenChangeNotify (0)
        // SAFETY: RRScreenChangeNotifyMask on the root.
        unsafe { (rr.XRRSelectInput)(self.dpy, self.root, 1) };
        true
    }

    /// Each connected output with a CRTC, the primary first.
    pub fn outputs(&self) -> Vec<Output> {
        let Some(rr) = self.rr else { return Vec::new() };
        let edid = self.atom("EDID");
        // SAFETY: our connection and its root.
        let res = unsafe { (rr.XRRGetScreenResourcesCurrent)(self.dpy, self.root) };
        if res.is_null() {
            return Vec::new();
        }
        // SAFETY: as above.
        let primary = unsafe { (rr.XRRGetOutputPrimary)(self.dpy, self.root) };
        // SAFETY: the resources just read: noutput outputs.
        let outputs = unsafe { core::slice::from_raw_parts((*res).outputs, (*res).noutput.max(0) as usize) };
        let mut list = Vec::new();
        for &o in outputs {
            // SAFETY: an output of these resources.
            let info = unsafe { (rr.XRRGetOutputInfo)(self.dpy, res, o) };
            if info.is_null() {
                continue;
            }
            // SAFETY: not null.
            let i = unsafe { &*info };
            let crtc = if i.connection == 0 && i.crtc != NONE {
                // SAFETY: the output's CRTC.
                unsafe { (rr.XRRGetCrtcInfo)(self.dpy, res, i.crtc) }
            } else {
                null_mut()
            };
            if !crtc.is_null() {
                // SAFETY: not null.
                let c = unsafe { &*crtc };
                if c.width > 0 && c.height > 0 {
                    // SAFETY: nameLen bytes.
                    let name = unsafe { core::slice::from_raw_parts(i.name.cast::<u8>(), i.name_len.max(0) as usize) };
                    let (mut t, mut f, mut n, mut left, mut data) = (0, 0, 0, 0, null_mut());
                    // SAFETY: five values of ours to write.
                    let r = unsafe { (rr.XRRGetOutputProperty)(self.dpy, o, edid, 0, 64, 0, 0, ANY_PROPERTY_TYPE, &mut t, &mut f, &mut n, &mut left, &mut data) };
                    let mut bytes = Vec::new();
                    if r == 0 && !data.is_null() {
                        if f == 8 {
                            // SAFETY: n bytes.
                            bytes = unsafe { core::slice::from_raw_parts(data, n as usize) }.to_vec();
                        }
                        // SAFETY: Xlib's allocation.
                        unsafe { (self.x.XFree)(data.cast()) };
                    }
                    // SAFETY: the resources' nmode modes.
                    let modes = unsafe { core::slice::from_raw_parts((*res).modes, (*res).nmode.max(0) as usize) };
                    // (not an interlaced or a double-scanned mode's: its frames are not dot clock over
                    // the totals apart -- RR_Interlace 0x10, RR_DoubleScan 0x20)
                    let refresh_hz = modes.iter().find(|m| m.id == c.mode).filter(|m| m.h_total > 0 && m.v_total > 0 && m.mode_flags & 0x30 == 0).map_or(0.0, |m| (m.dot_clock as f64 / (f64::from(m.h_total) * f64::from(m.v_total))) as f32);
                    list.push(Output { name: String::from_utf8_lossy(name).into_owned(), x: c.x, y: c.y, w: c.width as i32, h: c.height as i32, mm_width: i.mm_width, edid: bytes, primary: o == primary, refresh_hz });
                }
                // SAFETY: XRandR's allocation.
                unsafe { (rr.XRRFreeCrtcInfo)(crtc) };
            }
            // SAFETY: XRandR's allocation.
            unsafe { (rr.XRRFreeOutputInfo)(info) };
        }
        // SAFETY: XRandR's allocation.
        unsafe { (rr.XRRFreeScreenResources)(res) };
        list.sort_by_key(|o| !o.primary);
        list
    }

    // ---- events ----

    /// The next event (waiting for one when none is queued: ask [`Self::pending`] first).
    /// None for one with nothing in it for us.
    pub fn next_event(&self) -> Option<Event> {
        let mut e = XEvent { pad: [0; 24] };
        // SAFETY: an XEvent of ours to write.
        unsafe { (self.x.XNextEvent)(self.dpy, &mut e) };
        // SAFETY: every XEvent starts with its type.
        let kind = unsafe { e.type_ };
        // SAFETY (each arm): the member the type names is the one Xlib wrote.
        Some(match kind {
            KEY_PRESS | KEY_RELEASE => {
                // SAFETY: a key event.
                let k = unsafe { e.key };
                Event::Key { window: k.window, down: kind == KEY_PRESS, keycode: k.detail, state: k.state, time: k.time }
            }
            BUTTON_PRESS | BUTTON_RELEASE => {
                // SAFETY: a button event, laid out as a key event.
                let b = unsafe { e.key };
                Event::Button { window: b.window, down: kind == BUTTON_PRESS, button: b.detail, x: b.x, y: b.y, x_root: b.x_root, y_root: b.y_root, state: b.state, time: b.time }
            }
            MOTION_NOTIFY => {
                // SAFETY: a motion event.
                let m = unsafe { e.motion };
                Event::Motion { window: m.window, x: m.x, y: m.y, x_root: m.x_root, y_root: m.y_root, time: m.time }
            }
            ENTER_NOTIFY | LEAVE_NOTIFY => {
                // SAFETY: a crossing event.
                let c = unsafe { e.crossing };
                if kind == ENTER_NOTIFY { Event::Enter { window: c.window, x: c.x, y: c.y } } else { Event::Leave { window: c.window, mode: c.mode } }
            }
            FOCUS_IN | FOCUS_OUT => {
                // SAFETY: a focus event: window, mode, detail.
                let f = unsafe { e.small };
                Event::Focus { window: f.window, focused: kind == FOCUS_IN, mode: f.a }
            }
            EXPOSE => {
                // SAFETY: an expose event: window, x, y, width, height, count.
                let x = unsafe { e.small };
                if x.count != 0 {
                    return None;
                }
                Event::Expose { window: x.window }
            }
            MAP_NOTIFY => {
                // SAFETY: a map event: event, window.
                let m = unsafe { e.configure };
                Event::Map { window: m.window }
            }
            CONFIGURE_NOTIFY => {
                // SAFETY: a configure event.
                let c = unsafe { e.configure };
                Event::Configure { window: c.window, w: c.width, h: c.height, synthetic: c.send_event != 0 }
            }
            PROPERTY_NOTIFY => {
                // SAFETY: a property event.
                let p = unsafe { e.property };
                Event::Property { window: p.window, atom: p.atom, new_value: p.state == 0 }
            }
            SELECTION_CLEAR => {
                // SAFETY: a selection-clear event.
                let s = unsafe { e.selection_clear };
                Event::SelectionClear { selection: s.selection }
            }
            SELECTION_REQUEST => {
                // SAFETY: a selection request.
                let s = unsafe { e.selection_request };
                Event::SelectionRequest { requestor: s.requestor, selection: s.selection, target: s.target, property: s.property, time: s.time }
            }
            SELECTION_NOTIFY => {
                // SAFETY: a selection event.
                let s = unsafe { e.selection };
                Event::SelectionNotify { selection: s.selection, property: s.property }
            }
            CLIENT_MESSAGE => {
                // SAFETY: a client message.
                let c = unsafe { e.client };
                if c.format != 32 {
                    return None;
                }
                Event::ClientMessage { window: c.window, message_type: c.message_type, data: c.data }
            }
            GENERIC_EVENT => {
                // SAFETY: a generic event's cookie.
                let mut c = unsafe { e.cookie };
                if self.xi.is_none() || c.extension != self.xi_opcode {
                    return None;
                }
                // SAFETY: the cookie of the event just read.
                if unsafe { (self.x.XGetEventData)(self.dpy, &mut c) } == 0 {
                    return None;
                }
                // SAFETY: XInput's data for this evtype, until XFreeEventData.
                let out = unsafe { xi_event(c.evtype, c.data) };
                // SAFETY: the data XGetEventData made.
                unsafe { (self.x.XFreeEventData)(self.dpy, &mut c) };
                return out;
            }
            _ if self.rr.is_some() && kind == self.rr_event => Event::Screens,
            _ => return None,
        })
    }
}

/// # Safety
/// `data` is XInput2's event data of type `evtype`.
unsafe fn xi_event(evtype: c_int, data: Raw) -> Option<Event> {
    if evtype == XI_ENTER {
        // SAFETY: the caller's.
        let e = unsafe { &*data.cast::<XiEnterEvent>() };
        return Some(Event::XiEnter { window: e.event, x: e.event_x, y: e.event_y });
    }
    let touch = match evtype {
        XI_MOTION => None,
        XI_TOUCH_BEGIN => Some(Touch::Begin),
        XI_TOUCH_UPDATE => Some(Touch::Update),
        XI_TOUCH_END => Some(Touch::End),
        _ => return None,
    };
    // SAFETY: a device event.
    let e = unsafe { &*data.cast::<XiDeviceEvent>() };
    if let Some(touch) = touch {
        return Some(Event::XiTouch { window: e.event, touch, id: e.detail, x: e.event_x, y: e.event_y });
    }
    let mut valuators = Vec::new();
    let v = e.valuators;
    if !v.mask.is_null() {
        // SAFETY: mask_len bytes of mask.
        let mask = unsafe { core::slice::from_raw_parts(v.mask, v.mask_len.max(0) as usize) };
        let mut at = 0;
        for i in 0..mask.len() * 8 {
            if mask[i / 8] & (1 << (i % 8)) != 0 {
                // SAFETY: one value for each bit set, in order.
                valuators.push((i as i32, unsafe { *v.values.add(at) }));
                at += 1;
            }
        }
    }
    Some(Event::XiMotion { window: e.event, device: e.deviceid, x: e.event_x, y: e.event_y, emulated: e.flags & XI_POINTER_EMULATED != 0, valuators })
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: the connection this value opened; what was made on it goes with it.
        unsafe { (self.x.XCloseDisplay)(self.dpy) };
    }
}
