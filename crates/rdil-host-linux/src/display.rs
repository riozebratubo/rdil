//! What the Wayland and the X11 backends share, so there is one code path above them
//! (DIL's dil_desktop_linux.h): the windows as a backend reports them, what it heard, and
//! the [`Display`] interface the host drives.
//!
//! A backend writes the pointer's transitions, the size, the scale and the state into the
//! [`Window`] it keeps, and queues everything else as an [`Event`]; the host takes both once
//! a frame. The loop is the host's: it polls [`Display::fd`] with its own wake and timer.

use rdil_render::draw::{ClipRect, DrawList};
use rdil_sys::linux::egl;
use rdil_ui::desktop::{MouseState, PointerInput};
use rdil_ui::input::InputEvent;

/// One of the display's windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WinId(pub u32);

impl WinId {
    pub const MAIN: WinId = WinId(0);
}

/// A window as the backend reports it.
#[derive(Clone, Debug)]
pub struct Window {
    /// the drawable, px
    pub fb_w: i32,
    pub fb_h: i32,
    /// px per logical px
    pub scale: f32,
    pub logical_w: i32,
    pub logical_h: i32,
    pub maximised: bool,
    pub fullscreen: bool,
    /// where it is on the screen, px, when the backend knows (X11)
    pub x: i32,
    pub y: i32,
    pub has_pos: bool,
    /// the keyboard focus
    pub active: bool,
    /// minimised, or hidden behind another
    pub suspended: bool,
    /// the first configure has come: it may be drawn
    pub configured: bool,
    pub close_requested: bool,
    /// fb_w, fb_h or scale changed since the host last cleared this
    pub resized: bool,
    /// the backend wants a frame (expose, a resize, input)
    pub wants_frame: bool,
    /// shown just now, or uncovered: what is on the screen is not the frame shown last, and
    /// the next one is drawn whole
    pub uncovered: bool,
    /// the pointer's shape over it (Dil.CursorShape), as its last frame found
    pub cursor: i32,
    /// the pointer, since the last frame
    pub input: PointerInput,
    /// the pointer went out: told once
    pub pointer_left: bool,
    /// the platform took the pointer: what is held ends as a cancel
    pub cancel: bool,
    /// what the tree has heard of the mouse
    pub mouse: MouseState,
    /// a popup's: made again on its surface (an older Wayland shell's place_popup), so
    /// what it showed is gone and the next frame is drawn whole
    pub remapped: bool,
}

impl Default for Window {
    fn default() -> Window {
        Window {
            fb_w: 0,
            fb_h: 0,
            scale: 1.0,
            logical_w: 0,
            logical_h: 0,
            maximised: false,
            fullscreen: false,
            x: 0,
            y: 0,
            has_pos: false,
            active: false,
            suspended: false,
            configured: false,
            close_requested: false,
            resized: false,
            uncovered: false,
            wants_frame: false,
            cursor: 0,
            input: PointerInput { all_buttons: true, wheel_mods: -1, ..PointerInput::default() },
            pointer_left: false,
            cancel: false,
            mouse: MouseState::default(),
            remapped: false,
        }
    }
}

/// What a backend heard that is not a window's own state.
#[derive(Debug)]
pub enum Event {
    /// A key: its number and modifiers, what it types.
    Key { win: WinId, key: i32, mods: i32, text: String, down: bool, repeat: bool },
    /// The mouse's side button, or a three-finger swipe: Key_Back.
    Back { win: WinId, down: bool },
    /// The modifiers held changed (as bits).
    Modifiers(i32),
    /// A touch contact's or a pen's.
    Input { win: WinId, event: InputEvent },
    /// The input method: composed text (`commit`), or the preedit shown inline.
    Ime { commit: bool, text: String },
    /// The input method deletes around the cursor: UTF-8 bytes before and after it.
    ImeDelete { before: u32, after: u32 },
    /// Whether the app has the keyboard, and whether it is hidden.
    Lifecycle { active: bool, suspended: bool },
    /// The screens there are changed.
    Screens,
    /// Something dragged from another app, over a window (px).
    DragOver { win: WinId, x: f32, y: f32, mimes: Vec<String> },
    /// What the drag over a window allows and the keys held with it, as far as the window
    /// system tells (the window has not the keyboard): said before the DragOver it goes with,
    /// and by itself when the keys change.
    DragKeys { supported: i32, modifiers: i32 },
    /// The text/uri-list another app's drag carries, read before the drop (Wayland).
    DragCarries { uris: Vec<u8> },
    DragLeave { win: WinId },
    /// ...and dropped: what it carried, by type.
    Drop { win: WinId, x: f32, y: f32, data: Vec<(String, Vec<u8>)> },
    /// A drag of ours going out ended: whether it was taken, and as a move.
    DragOutEnded { taken: bool, moved: bool },
    /// The popups in windows of their own are to close (DIL's dismiss_popup_windows): the
    /// compositor took one down (Wayland's popup_done), or the window manager moved a
    /// window of ours (X11), which would leave them behind.
    DismissPopups,
}

#[derive(Clone, Debug, Default)]
pub struct WindowSpec {
    pub title: String,
    /// the Wayland app_id (the .desktop file's name) and X11's WM_CLASS
    pub app_id: String,
    /// logical px
    pub width: i32,
    pub height: i32,
    pub min_w: i32,
    pub min_h: i32,
    pub maximised: bool,
    /// never show it (tests)
    pub hidden: bool,
}

/// A Window element's window.
#[derive(Clone, Debug, Default)]
pub struct ChildSpec {
    pub title: String,
    /// logical px
    pub width: i32,
    pub height: i32,
    /// x, y say where it goes (X11; Wayland places a window itself)
    pub position: Option<(i32, i32)>,
    pub frameless: bool,
    /// no taskbar entry
    pub tool: bool,
    pub dialog: bool,
    pub stay_on_top: bool,
    /// whose transient it is; None with `independent` unset: the main window's
    pub owner: Option<WinId>,
    pub independent: bool,
}

/// A popup's window (DIL's host::PopupSpec): borderless, never given the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PopupSpec {
    /// the window it was opened from
    pub owner: WinId,
    /// where it goes, in the owner's buffer px (Popup::window_frame())
    pub frame: rdil_ui::Rect,
    /// see-through room round its content, buffer px (Popup::window_pad())
    pub pad: f32,
    /// lets every press through (a tooltip)
    pub passive: bool,
}

/// What an input method is told of the focused editor.
#[derive(Clone, Debug, PartialEq)]
pub struct ImeContext {
    /// the caret in window px: where a candidate list goes
    pub caret: rdil_ui::Rect,
    /// the text, and the cursor's and anchor's byte offsets in it
    pub text: String,
    pub cursor: usize,
    pub anchor: usize,
    /// inputMethodHints
    pub hints: i32,
    pub password: bool,
}

/// How a window's frame is presented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presenter {
    Egl,
    /// the host's own (Vulkan): the backend only paces
    Own,
}

/// DIL_INLINE_POPUPS=1: popups drawn over the window they were opened from, as before
/// DIL's 2026-10-27.
pub(crate) fn inline_popups() -> bool {
    std::env::var("DIL_INLINE_POPUPS").is_ok_and(|v| !v.is_empty() && !v.starts_with('0'))
}

/// The host's clock, seconds: what input is stamped with.
pub fn now() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

/// A connection to a window system and its windows.
pub trait Display {
    /// "wayland" or "x11"
    fn name(&self) -> &'static str;

    fn window(&mut self, id: WinId) -> Option<&mut Window>;
    fn events(&mut self) -> Vec<Event>;

    // ---- the loop ----
    /// The fds to poll for input.
    fn fds(&self) -> Vec<std::os::fd::RawFd>;
    /// Flushes requests, takes the read intent. False: events are already queued, so call
    /// dispatch() at once rather than sleeping.
    fn prepare(&mut self) -> bool;
    /// Reads (`readable`: poll said so) and handles what arrived.
    fn dispatch(&mut self, readable: bool);
    /// How long until a held key repeats, ms.
    fn repeat_timeout_ms(&self) -> Option<u32>;
    fn repeat_tick(&mut self);

    // ---- windows ----
    fn create_child(&mut self, spec: &ChildSpec) -> Option<WinId>;
    fn destroy_child(&mut self, id: WinId);
    fn set_title(&mut self, id: WinId, title: &str);
    fn set_fullscreen(&mut self, id: WinId, on: bool);
    fn set_maximised(&mut self, id: WinId, on: bool);
    fn minimise(&mut self, id: WinId);
    fn show(&mut self, id: WinId);
    /// The first frame is drawn and the main window is not to be shown (a tray app that
    /// starts hidden, an app whose every window is a Window element): until show() it is no
    /// window of the desktop's at all. Wayland, where a toplevel with nothing drawn in it
    /// still had a button in GNOME's dock.
    fn stay_hidden(&mut self) {}
    /// Off the screen with the app still running (X11 unmaps; Wayland minimises).
    fn hide(&mut self, id: WinId);
    /// Brought to the front, with a launcher's activation token (may be empty).
    fn raise(&mut self, id: WinId, token: &str);
    /// Logical px, 0 for no limit.
    fn set_size_limits(&mut self, id: WinId, min: (i32, i32), max: (i32, i32));
    fn resize(&mut self, id: WinId, w: i32, h: i32);
    /// X11 only.
    fn move_to(&mut self, _id: WinId, _x: i32, _y: i32) {}
    /// Where the main window opens, in px of the virtual desktop (X11 only: under Wayland
    /// the compositor picks).
    fn place(&mut self, _x: i32, _y: i32) {}
    fn show_cursor(&mut self, id: WinId, dil_shape: i32);
    fn set_cursor_theme(&mut self, _name: &str, _size: i32) {}

    // ---- popups in windows of their own (DIL's Windowing, 2026-10-27) ----
    /// Whether create_popup() works: popups are then shown in windows of their own.
    /// DIL_INLINE_POPUPS=1 keeps them inside the window they were opened from.
    fn popups(&self) -> bool {
        false
    }
    /// Whether a popup's window can be see-through round its content (PopupSpec::pad),
    /// where its shadow is drawn: Wayland's can; X11's are opaque, the popup's own size.
    fn popups_see_through(&self) -> bool {
        true
    }
    /// A popup's window, not shown until its first frame is drawn ([`Display::show`]).
    fn create_popup(&mut self, _spec: &PopupSpec) -> Option<WinId> {
        None
    }
    /// Moves and resizes a popup's window to `spec.frame` (its layer moved it).
    fn place_popup(&mut self, _id: WinId, _spec: &PopupSpec) {}
    /// The work area of the screen `owner` is on, in that window's buffer px: what a popup
    /// opened from it may cover. With `at` (in those px): the screen that rectangle is
    /// most on instead, where the backend can tell.
    fn work_area(&mut self, _owner: WinId, _at: Option<rdil_ui::Rect>) -> Option<rdil_ui::Rect> {
        None
    }

    // ---- drawing ----
    /// The context every window is drawn with.
    fn context(&self) -> Option<&egl::Context>;
    fn make_current(&mut self, id: WinId) -> bool;
    /// After drawing another window: no window's surface stays bound. Binding the main
    /// one again here would have Mesa take its next back buffer at once, at the size of
    /// now, and a resize arriving before the next frame would then be drawn into the old
    /// one (a maximised window left with its content off the top).
    fn release_current(&mut self) {
        if !self.context().is_some_and(|c| c.make_current(None)) {
            self.make_current(WinId::MAIN);
        }
    }
    /// The context was lost (swap() said so): a new one, current on the main window. False:
    /// none could be made.
    fn renew_context(&mut self) -> bool {
        false
    }
    /// Whether the main window is on the screen as far as the app has asked: false before
    /// show() and after a hide() that really takes it off (X11 unmaps; a Wayland toplevel
    /// is only minimised, which its user can undo, so there this stays true after the
    /// first show()).
    fn shows(&self) -> bool {
        true
    }
    /// Whether a frame may be drawn now (false while the compositor has not asked for the
    /// next).
    fn can_draw(&mut self, id: WinId) -> bool;
    /// can_draw() for a frame input asked for (a press, a key, a scroll): Wayland lets one
    /// such frame per compositor frame past a pending frame callback, so a click while a
    /// spinner turns is drawn now instead of a frame later (DIL's, 2026-12-14).
    fn can_draw_for_input(&mut self, id: WinId) -> bool {
        self.can_draw(id)
    }
    /// Before a present: what paces the next frame.
    fn begin_present(&mut self, id: WinId);
    /// Shows the frame; `changed` is what it changed (GL rows, from the bottom). False:
    /// the context is lost.
    fn swap(&mut self, id: WinId, changed: Option<ClipRect>) -> bool;
    fn buffer_age(&mut self, id: WinId) -> i32;
    fn set_damage(&mut self, id: WinId, r: ClipRect);
    fn set_presenter(&mut self, p: Presenter);
    /// The window system's own handles, for Vulkan.
    fn native_window(&mut self, id: WinId) -> Option<rdil_sys::vulkan::NativeWindow>;

    // ---- the title bar rdil draws itself (no frame from anywhere else) ----
    /// Its height in px; 0 when the window has a frame.
    fn titlebar_height(&self) -> i32 {
        0
    }
    fn draw_titlebar(&mut self, _dl: &mut DrawList, _window_colour: u32) {}

    // ---- the system ----
    fn set_keep_awake(&mut self, on: bool);
    fn clipboard_types(&mut self) -> Vec<String>;
    fn clipboard_read(&mut self, mime: &str) -> Option<Vec<u8>>;
    fn clipboard_put(&mut self, items: Vec<(String, Vec<u8>)>);
    /// The window as a portal's parent_window ("" when it cannot be named).
    fn portal_parent(&self) -> String {
        String::new()
    }
    /// What the focused editor tells the input method; None when none is focused.
    fn set_ime(&mut self, context: Option<&ImeContext>);
    fn screens(&mut self) -> Vec<rdil_ui::screen::Info>;
    /// Which of them a window is on.
    fn screen_of(&mut self, id: WinId) -> usize;
    /// That screen's refresh rate, 0 when unknown.
    fn refresh_hz(&mut self, _id: WinId) -> f32 {
        0.0
    }
    /// Accepts or refuses the drag over a window.
    fn drag_accept(&mut self, _accept: bool) {}
    /// ...with the action it would be taken with (Dil.DropAction's; 0: refused).
    /// `after_frame`: said after a frame, which has heard the keys last told.
    fn drag_answer(&mut self, action: i32, _after_frame: bool) {
        self.drag_accept(action != 0);
    }
    /// An xdg-activation token for a program the app is about to start, made with the last
    /// input the app had: handed over as XDG_ACTIVATION_TOKEN, it lets that program's window
    /// come to the front. Waits for the compositor's answer. Empty where there is no such
    /// thing (X11, an old compositor) or no window of the app has had input.
    fn launch_token(&mut self) -> String {
        String::new()
    }
    /// A drag of ours going out. False when the backend cannot.
    fn drag_out(&mut self, _data: Vec<(String, Vec<u8>)>, _allow_move: bool) -> bool {
        false
    }
}

fn forced(force: &str) -> String {
    if force.is_empty() { std::env::var("DIL_BACKEND").unwrap_or_default() } else { force.to_string() }
}

/// Whether open() tries Wayland first.
pub(crate) fn wants_wayland(force: &str) -> bool {
    let forced = forced(force);
    if forced.is_empty() { std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) } else { forced == "wayland" }
}

/// Wayland when WAYLAND_DISPLAY is set, else X11; `force` ("wayland" or "x11": --backend,
/// DIL_BACKEND) overrides. None when neither could be opened.
pub fn open(spec: &WindowSpec, force: &str) -> Option<Box<dyn Display>> {
    let forced = forced(force);
    let want_wl = wants_wayland(&forced);
    let want_x = forced.is_empty() || forced == "x11";
    if want_wl {
        if let Some(d) = crate::wayland::Wayland::open(spec) {
            return Some(Box::new(d));
        }
        rdil_core::log::info("rdil", if want_x { "Wayland could not be used; trying X11" } else { "Wayland could not be used" });
    }
    if want_x { crate::x11::open(spec) } else { None }
}
