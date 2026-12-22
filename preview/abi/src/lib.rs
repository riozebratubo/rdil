//! What crosses between rdil-preview.exe (the shell) and the reload DLL (the world) (D68):
//! plain C types only. The shell owns the window, the file watcher and the rebuild; the
//! world -- the runtime, the generated screens, the panel -- is in the DLL and exports the
//! calls named here. On a reload the old world stops and writes a [`Handover`], the shell
//! loads the new DLL and starts it with that, and nothing Rust-typed ever crosses.

#![no_std]

/// Moves when anything here changes: a world built against another version refuses to
/// start rather than misread the handover.
pub const VERSION: u32 = 2;

/// The handover's bytes: `key\tvalue` lines (the component, the device, the zoom, the
/// properties and scroll positions kept), UTF-8.
pub const HANDOVER_BYTES: usize = 64 * 1024;

#[repr(C)]
pub struct Handover {
    pub version: u32,
    pub len: u32,
    pub bytes: [u8; HANDOVER_BYTES],
}

impl Handover {
    pub const fn empty() -> Handover {
        Handover { version: VERSION, len: 0, bytes: [0; HANDOVER_BYTES] }
    }

    /// The text, or "" when it is not UTF-8 or of another version.
    pub fn text(&self) -> &str {
        if self.version != VERSION {
            return "";
        }
        let n = (self.len as usize).min(HANDOVER_BYTES);
        core::str::from_utf8(&self.bytes[..n]).unwrap_or("")
    }

    /// As much of `s` as fits, cut at a line's end.
    pub fn set_text(&mut self, s: &str) {
        let mut n = s.len().min(HANDOVER_BYTES);
        if n < s.len() {
            n = s[..n].rfind('\n').map_or(0, |i| i + 1);
        }
        self.bytes[..n].copy_from_slice(&s.as_bytes()[..n]);
        self.len = n as u32;
        self.version = VERSION;
    }
}

/// `rdil_world_start(hwnd, args, args_len, handover) -> i32`: the world up on the shell's
/// window. `args` are the command line's arguments, each ended by a NUL; `handover` is
/// null on the first start. [`STARTED`] when it started; otherwise the process's exit
/// code (0 after a `--list`, 2 for a bad argument).
pub const STARTED: i32 = -1;

pub type StartFn = unsafe extern "C" fn(hwnd: isize, args: *const u8, args_len: usize, handover: *const Handover) -> i32;

/// `rdil_world_message(hwnd, msg, wp, lp, result) -> i32`: a window message of the shell's
/// window. 1 when the world answered it (`*result` is the answer); 0 for DefWindowProc.
pub type MessageFn = unsafe extern "C" fn(hwnd: isize, msg: u32, wp: usize, lp: isize, result: *mut isize) -> i32;

/// `rdil_world_frame() -> i32`: one pass -- a frame of the device and the panel, the
/// scripted input, a shot. [`FRAME_GO_ON`], or the exit code the run ends with.
pub type FrameFn = unsafe extern "C" fn() -> i32;
pub const FRAME_GO_ON: i32 = -1;

/// `rdil_world_stop(handover)`: everything the world holds let go of, the window left as
/// it was, and what the next world takes over written (when `handover` is not null).
pub type StopFn = unsafe extern "C" fn(handover: *mut Handover);

/// `rdil_world_note(kind, text, len)`: what the shell tells the world.
pub type NoteFn = unsafe extern "C" fn(kind: u32, text: *const u8, len: usize);
/// The last rebuild failed: `text` is the build's output.
pub const NOTE_BUILD_FAILED: u32 = 1;
/// A rebuild started (`text` empty) -- the panel says so.
pub const NOTE_BUILDING: u32 = 2;
/// How many files are watched (`text` is the number).
pub const NOTE_WATCHING: u32 = 3;
/// Watching was turned on or off (`text` "1" or "0").
pub const NOTE_WATCH_ON: u32 = 4;

/// `rdil_world_take_request() -> u32`: what the world asks of the shell since the last call.
pub type TakeRequestFn = unsafe extern "C" fn() -> u32;
/// Reload now (F5, the panel's button).
pub const REQUEST_RELOAD: u32 = 1;
/// Watching for saves turned on or off (the panel's check box).
pub const REQUEST_TOGGLE_WATCH: u32 = 2;

/// The Linux shell's calls (D72), which the Mac's shell (R12) speaks too. There the shell owns the window and the OpenGL context,
/// which is current whenever it calls the world; the world draws into it, or -- with
/// `--renderer vulkan` -- presents to the native window itself. The messages of Windows
/// are plain structs here, and what the world asks of the window it asks through [`linux::Host`].
/// [`StopFn`], [`NoteFn`] and [`TakeRequestFn`] are the same on both.
pub mod linux {
    use super::Handover;
    use core::ffi::c_void;

    /// [`Info::native`]: draw into the current OpenGL context.
    pub const NATIVE_NONE: u32 = 0;
    /// [`Info::native`]: a `wl_display*` and a `wl_surface*`, for Vulkan.
    pub const NATIVE_WAYLAND: u32 = 1;
    /// [`Info::native`]: a `Display*` and a `Window`, for Vulkan.
    pub const NATIVE_XLIB: u32 = 2;
    /// [`Info::native`]: the Mac's shell (R12, which speaks this same ABI): an
    /// `NSOpenGLContext*` (the one current, which the world's own windows share) and the
    /// `NSView*` it draws in.
    pub const NATIVE_COCOA: u32 = 3;

    /// The window as it is now.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Info {
        pub fb_w: i32,
        pub fb_h: i32,
        /// px per logical px
        pub scale: f32,
        /// the screen's refresh rate, 0 when unknown
        pub refresh_hz: f32,
        /// the screen's free area, px (0 when unknown): what the first window must fit
        pub area_w: i32,
        pub area_h: i32,
        /// seconds since the shell started
        pub uptime: f64,
        pub native: u32,
        pub native_display: usize,
        pub native_window: u64,
    }

    /// Takes bytes the shell hands out, which live for the call.
    pub type SinkFn = unsafe extern "C" fn(ctx: *mut c_void, bytes: *const u8, len: usize);

    /// One type of a clipboard offer.
    #[repr(C)]
    pub struct ClipItem {
        pub mime: *const u8,
        pub mime_len: usize,
        pub data: *const u8,
        pub data_len: usize,
    }

    /// What the world asks of the shell's window. The shell keeps it for as long as it runs.
    #[repr(C)]
    pub struct Host {
        pub set_title: unsafe extern "C" fn(text: *const u8, len: usize),
        /// the drawable wanted, px, and the window shown
        pub resize: unsafe extern "C" fn(w: i32, h: i32),
        /// the clipboard's types, one call of `sink` each
        pub clipboard_types: unsafe extern "C" fn(sink: SinkFn, ctx: *mut c_void),
        /// 1 and one call of `sink` when the clipboard has `mime`, else 0
        pub clipboard_read: unsafe extern "C" fn(mime: *const u8, len: usize, sink: SinkFn, ctx: *mut c_void) -> u32,
        pub clipboard_put: unsafe extern "C" fn(items: *const ClipItem, count: usize),
        /// wakes the shell's loop, from any thread
        pub wake: unsafe extern "C" fn(),
        // ---- Window elements: windows of their own, which only the shell can make ----
        /// the new window's id, or [`NO_WINDOW`]
        pub child_create: unsafe extern "C" fn(spec: *const ChildSpec) -> u32,
        pub child_destroy: unsafe extern "C" fn(win: u32),
        /// one of the SET_* on a window (0: the main one), with its numbers and bytes
        pub child_set: unsafe extern "C" fn(win: u32, what: u32, a: i32, b: i32, c: i32, d: i32, text: *const u8, len: usize),
        /// 1 and `out` filled when there is such a window; a close request is told once
        pub child_state: unsafe extern "C" fn(win: u32, out: *mut ChildState) -> u32,
        pub child_can_draw: unsafe extern "C" fn(win: u32) -> u32,
        /// the OpenGL context bound to that window's surface (0: the main one)
        pub child_make_current: unsafe extern "C" fn(win: u32) -> u32,
        pub child_swap: unsafe extern "C" fn(win: u32) -> u32,
        // ---- drag and drop, the input method ----
        /// accepts or refuses the drag over a window ([`EVENT_DRAG_OVER`])
        pub drag_accept: unsafe extern "C" fn(accept: u32),
        /// a drag of the world's going out; 1 when it started
        pub drag_out: unsafe extern "C" fn(items: *const ClipItem, count: usize, allow_move: u32) -> u32,
        /// what the focused editor tells the input method; null when none is focused
        pub set_ime: unsafe extern "C" fn(ime: *const Ime),
    }

    /// `child_create`'s answer when no window could be made.
    pub const NO_WINDOW: u32 = u32::MAX;

    /// [`ChildSpec::flags`]
    pub const CHILD_FRAMELESS: u32 = 1;
    pub const CHILD_TOOL: u32 = 2;
    pub const CHILD_DIALOG: u32 = 4;
    pub const CHILD_ON_TOP: u32 = 8;
    pub const CHILD_INDEPENDENT: u32 = 16;
    /// `x`, `y` say where it goes
    pub const CHILD_PLACED: u32 = 32;

    /// A Window element's window to be; sizes in logical px.
    #[repr(C)]
    pub struct ChildSpec {
        pub title: *const u8,
        pub title_len: usize,
        pub width: i32,
        pub height: i32,
        pub x: i32,
        pub y: i32,
        pub flags: u32,
        /// whose transient it is, or [`NO_WINDOW`]
        pub owner: u32,
    }

    /// `child_set`'s `what`: the title is the bytes.
    pub const SET_TITLE: u32 = 1;
    /// `a`, `b`: x and y (X11)
    pub const SET_MOVE: u32 = 2;
    /// `a`, `b`: width and height
    pub const SET_SIZE: u32 = 3;
    pub const SET_FULLSCREEN: u32 = 4;
    pub const SET_MAXIMISED: u32 = 5;
    pub const SET_MINIMISE: u32 = 6;
    pub const SET_HIDE: u32 = 7;
    pub const SET_SHOW: u32 = 8;
    /// the bytes: an activation token
    pub const SET_RAISE: u32 = 9;
    /// `a`, `b`: the smallest width and height; `c`, `d`: the largest (0: none)
    pub const SET_LIMITS: u32 = 10;
    /// `a`: the Dil.CursorShape over it
    pub const SET_CURSOR: u32 = 11;

    /// [`ChildState::flags`]
    pub const STATE_MAXIMISED: u32 = 1;
    pub const STATE_FULLSCREEN: u32 = 2;
    pub const STATE_HAS_POS: u32 = 4;
    pub const STATE_ACTIVE: u32 = 8;
    pub const STATE_SUSPENDED: u32 = 16;
    pub const STATE_CONFIGURED: u32 = 32;
    pub const STATE_CLOSE: u32 = 64;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct ChildState {
        pub fb_w: i32,
        pub fb_h: i32,
        pub logical_w: i32,
        pub logical_h: i32,
        pub scale: f32,
        pub x: i32,
        pub y: i32,
        pub flags: u32,
    }

    /// The focused editor, for the input method. `cursor` and `anchor` are byte offsets.
    #[repr(C)]
    pub struct Ime {
        pub caret_x: f32,
        pub caret_y: f32,
        pub caret_w: f32,
        pub caret_h: f32,
        pub text: *const u8,
        pub len: usize,
        pub cursor: usize,
        pub anchor: usize,
        pub hints: i32,
        pub password: u32,
    }

    /// A button going down or up.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Change {
        pub x: f32,
        pub y: f32,
        pub down: u32,
        pub button: u32,
        pub mods: i32,
    }

    /// [`Pointer::flags`]: it went out of the window.
    pub const POINTER_LEFT: u32 = 1;
    /// ...the platform took it: what is held ends as a cancel.
    pub const POINTER_CANCEL: u32 = 2;

    /// The mouse over one window since the last call.
    #[repr(C)]
    pub struct Pointer {
        pub win: u32,
        pub flags: u32,
        pub x: f32,
        pub y: f32,
        pub valid: u32,
        pub wheel_x: f32,
        pub wheel_y: f32,
        pub changes: *const Change,
        pub count: usize,
    }

    /// [`Event::kind`]: `key`, `mods`, `down`, `repeat` and `text` say which.
    pub const EVENT_KEY: u32 = 1;
    /// [`Event::kind`]: the modifiers held are `mods`.
    pub const EVENT_MODIFIERS: u32 = 2;
    /// [`Event::kind`]: a finger or a pen; `down` is a TOUCH_*.
    pub const EVENT_TOUCH: u32 = 3;
    /// [`Event::kind`]: the window got the keyboard (`down` 1) or lost it; `repeat` 1 when
    /// it is not seen at all (minimised).
    pub const EVENT_ACTIVE: u32 = 4;
    /// [`Event::kind`]: the input method's `text`, committed (`down` 1) or still composed.
    pub const EVENT_IME: u32 = 5;
    /// [`Event::kind`]: it deletes `key` bytes before the cursor and `mods` after it.
    pub const EVENT_IME_DELETE: u32 = 6;
    /// [`Event::kind`]: a drag at `x`, `y` over `win`, offering the types in `text` (a line
    /// each); answered with [`Host::drag_accept`].
    pub const EVENT_DRAG_OVER: u32 = 7;
    pub const EVENT_DRAG_LEAVE: u32 = 8;
    /// [`Event::kind`]: dropped at `x`, `y`, carrying `items`.
    pub const EVENT_DROP: u32 = 9;
    /// [`Event::kind`]: the world's drag ended, taken (`down` 1), as a move (`repeat` 1).
    pub const EVENT_DRAG_ENDED: u32 = 10;
    pub const TOUCH_PRESS: u32 = 0;
    pub const TOUCH_MOVE: u32 = 1;
    pub const TOUCH_RELEASE: u32 = 2;
    pub const TOUCH_CANCEL: u32 = 3;

    #[repr(C)]
    pub struct Event {
        pub kind: u32,
        pub key: i32,
        pub mods: i32,
        pub down: u32,
        pub repeat: u32,
        pub text: *const u8,
        pub len: usize,
        pub x: f32,
        pub y: f32,
        pub id: i32,
        /// 1: a pen
        pub pen: u32,
        pub pressure: f32,
        /// the window it happened in (0: the main one)
        pub win: u32,
        pub items: *const ClipItem,
        pub count: usize,
    }

    /// `rdil_world_start`: as [`super::StartFn`], with the shell's calls and window.
    pub type StartFn = unsafe extern "C" fn(host: *const Host, info: *const Info, args: *const u8, args_len: usize, handover: *const Handover) -> i32;
    /// `rdil_world_pointer`
    pub type PointerFn = unsafe extern "C" fn(pointer: *const Pointer);
    /// `rdil_world_event`
    pub type EventFn = unsafe extern "C" fn(event: *const Event);
    /// `rdil_world_frame`: as [`super::FrameFn`], with the window as it is.
    pub type FrameFn = unsafe extern "C" fn(info: *const Info) -> i32;
}
