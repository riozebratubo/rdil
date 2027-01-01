//! What is drawn above the screen: a combo box's list, a menu, a dialog or a drawer
//! (dil_popup.h / .cpp, and the overlay stack of dil_input.cpp).
//!
//! A popup is an item with no parent, so nothing places or paints it where it was written.
//! The [`Popup`] gives it a rectangle in the frame's coordinates, worked out from the
//! control it belongs to, and [`overlay::paint`] draws it after everything else. It is
//! kept in the [`Cx`] and named by a [`PopupId`].
//!
//! What is called from elsewhere, as DIL's runtime calls `dil::overlay`:
//! [`overlay::layout`] after a component's layout, [`overlay::paint`] after it painted,
//! [`overlay::hit`] / [`overlay::pressed_elsewhere`] / [`overlay::blocks`] before routing
//! asks the tree, [`overlay::key_root`] for the keys, and [`close_top`] for Back and
//! Escape.
//!
//! Not here: popups in windows of their own (DIL's PopupHost), which wait for the hosts.

use crate::cx::Cx;
use crate::input::{Args, Dispatch, Fire, HandlerId, fire};
use crate::item::{ItemId, Tree};
use crate::values::{Color, Constraints, Ctx, Rect, SessionId, Size, UNBOUNDED, Vec2};
use rdil_render::draw::{ClipRect, Corners, DrawList, Flush, Mat2D};

/// Where on the screen it goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// under the control that opened it, or over it: a combo box
    #[default]
    Anchor,
    /// in the middle of the screen: a Popup or a Dialog
    Center,
    /// at `x`, `y`: a menu where the finger went down, a tooltip
    Point,
    /// the whole screen, and what is inside places itself: a Drawer
    Fill,
    /// centred over `over`: a submenu opened where its menu was
    Over,
    /// beside the popup its anchor is in, level with the anchor: a cascading submenu
    Side,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopupId(u32);

/// One popup. The fields are what the control sets; lengths are dp. Open and close it with
/// [`open`] and [`close`].
#[derive(Clone, Debug)]
pub struct Popup {
    /// what to draw: an item with no parent, owned by the component that wrote it
    pub content: Option<ItemId>,
    /// the control it belongs to
    pub anchor: Option<ItemId>,
    pub place: Place,
    /// below the anchor by this much
    pub gap: f32,
    /// 0: as wide as the anchor
    pub width: f32,
    /// 0: as tall as its content wants
    pub max_height: f32,
    /// anchored, but as wide as what is in it
    pub hug: bool,
    /// anchored (and hugging): its middle over the anchor's middle rather than its leading
    /// edge on the anchor's -- where every style puts a tooltip
    pub center_on_anchor: bool,
    /// Center and Point: as wide as its content is with no room to fill
    pub natural_width: bool,
    /// ...and the least that width is, in dp (0: none): a dialog of a short title over a
    /// field that fills was as narrow as its buttons
    pub natural_min: f32,
    /// exactly `width` wide; without it a given width is the least it takes
    pub fixed_width: bool,
    /// Anchor: its top on the anchor's top
    pub over_anchor: bool,
    /// Anchor: above the anchor first (a ToolTip)
    pub prefer_above: bool,
    /// Point: where it goes
    pub x: f32,
    pub y: f32,
    /// Over: the rectangle it is centred over, in frame px
    pub over: Rect,
    /// Side: how far it comes over the popup it is beside
    pub overlap: f32,
    /// Side: how far above the anchor's top
    pub side_dy: f32,
    /// a cascading submenu: the popup it was opened from stays up under it
    pub cascaded: bool,
    /// how close to the screen's edges it may come
    pub margin: f32,
    /// each side's own when 0 or more; negative is `margin`
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub margin_left: f32,
    pub margin_right: f32,
    /// Anchor keeps the margins too
    pub anchor_margins: bool,
    /// whether what is under it hears a press at all while it is up
    pub modal: bool,
    pub dismiss_on_press: bool,
    pub close_on_escape: bool,
    /// a press on the anchor is spent on the closing
    pub swallow_anchor_press: bool,
    /// what a native menu is
    pub menu_like: bool,
    /// Where the control it belongs to was written, when that is not `anchor`: which
    /// window it is part of (a dialog written inside a Window belongs to that Window's
    /// window, whatever frame opens it), and what an accessibility tree calls its
    /// opener. None: the anchor's. Read by a host that gives popups windows (R9).
    pub origin: Option<ItemId>,
    /// In a window of its own: on the monitor where it opens -- its anchor, its point --
    /// rather than the one most of its opener's window is on. A menu, a combo box's
    /// list. A host's (R9).
    pub own_monitor: bool,
    /// told when a press elsewhere, Back or another popup closed it
    pub on_dismiss: Option<Fire>,
    /// Back or Escape came to it while it does not close on them (close_on_escape off):
    /// it takes the key, modal or not, and is told -- a dialog whose content has a step
    /// of its own to go back first (a calendar's page of years). None: as before, taken
    /// in silence when modal, walked past when not.
    pub on_back: Option<Fire>,
    /// painted over what it covers
    pub scrim: Color,
    /// hears no pointer at all: a tooltip
    pub passive: bool,
    /// whether keys may be its at all
    pub takes_keys: bool,
    /// the transitions, ms; 0 is at once. Set before opening.
    pub enter_ms: f32,
    pub exit_ms: f32,
    /// the size it grows from as it opens
    pub enter_scale: f32,

    open: bool,
    /// closed, still fading out
    going: bool,
    /// how far in it is: 0 gone, 1 there
    shown: f32,
    /// when that was last stepped; negative: from this frame on
    moved_at: f64,
    /// where it was last drawn
    frame: Rect,
    /// the bounds it was last drawn in: a layout in others' is not its own
    screen: Rect,
    /// The input session of the frames it belongs to, once a pass of them has claimed it
    /// (DIL's claimed_ / session_): where its keys arrive and where it is placed from.
    claimed: bool,
    session: SessionId,
    /// a Window's layer, claimed for its window ([`claim`])
    own_window: bool,
    /// its own window's session, from the PopupHost; and the one it had before it last
    /// closed
    surface: Option<SessionId>,
    was_surface: Option<SessionId>,
    /// the see-through room its own window keeps round it for its shadow, px
    window_pad: f32,
    /// how far what it holds paints past its frame, as its own window last drew it, px
    paints_past: f32,
}

impl Default for Popup {
    fn default() -> Popup {
        Popup {
            content: None,
            anchor: None,
            place: Place::Anchor,
            gap: 4.0,
            width: 0.0,
            max_height: 0.0,
            hug: false,
            center_on_anchor: false,
            natural_width: false,
            natural_min: 0.0,
            fixed_width: false,
            over_anchor: false,
            prefer_above: false,
            x: 0.0,
            y: 0.0,
            over: Rect::default(),
            overlap: 0.0,
            side_dy: 0.0,
            cascaded: false,
            margin: 8.0,
            margin_top: -1.0,
            margin_bottom: -1.0,
            margin_left: -1.0,
            margin_right: -1.0,
            anchor_margins: false,
            modal: false,
            dismiss_on_press: true,
            close_on_escape: true,
            swallow_anchor_press: false,
            menu_like: false,
            origin: None,
            own_monitor: false,
            on_dismiss: None,
            on_back: None,
            scrim: Color::new(0),
            passive: false,
            takes_keys: true,
            enter_ms: 0.0,
            exit_ms: 0.0,
            enter_scale: 1.0,
            open: false,
            going: false,
            shown: 1.0,
            moved_at: -1.0,
            frame: Rect::default(),
            screen: Rect::default(),
            claimed: false,
            session: SessionId::MAIN,
            own_window: false,
            surface: None,
            was_surface: None,
            window_pad: 0.0,
            paints_past: 0.0,
        }
    }
}

/// What placing a popup is worked out from, in frame px.
#[derive(Clone, Copy, Debug)]
struct Around {
    scale: f32,
    /// the room it may use (the monitor's work area for a popup with a window of its own)
    bounds: Rect,
    /// the frame that opened it (DIL's c.bounds): where Center and Point are measured from
    view: Rect,
    /// the anchor as drawn; the bounds without one
    anchor: Rect,
    /// the root the anchor is in, for [`Place::Side`]
    beside: Rect,
    /// the language reads right to left
    rtl: bool,
}

impl Popup {
    pub fn opened(&self) -> bool {
        self.open
    }

    /// Drawn at all: open, or still fading out.
    pub fn showing(&self) -> bool {
        self.open || self.going
    }

    /// Where it was last drawn; empty until it has been. For a popup in a window of its
    /// own, in the coordinates of the window it was opened from: where that window is to
    /// put it.
    pub fn frame(&self) -> Rect {
        self.frame
    }

    /// A popup in a window of its own: that window, in the same coordinates -- frame()
    /// with room round it for the shadow a style throws.
    pub fn window_frame(&self) -> Rect {
        let d = self.window_pad;
        Rect::new(self.frame.x - d, self.frame.y - d, self.frame.w + 2.0 * d, self.frame.h + 2.0 * d)
    }

    pub fn window_pad(&self) -> f32 {
        self.window_pad
    }

    /// The session of the frames that opened it (where its keys arrive), once claimed.
    pub fn owner_session(&self) -> SessionId {
        self.session
    }

    /// Its own window's session, if a host gave it one.
    pub fn window_session(&self) -> Option<SessionId> {
        self.surface
    }

    /// Where it goes and how big. `measure` is the content's.
    fn where_to(&self, a: &Around, measure: &mut dyn FnMut(Constraints) -> Size) -> Rect {
        let Around { scale, bounds, view, anchor, beside, rtl } = *a;
        let room = bounds;
        let (width, margin, place) = (self.width, self.margin, self.place);

        // How big it wants to be, inside what is left of the room it has.
        let roomw = (room.w - 2.0 * margin * scale).max(1.0);
        let max_w = if width > 0.0 {
            width * scale
        } else if place == Place::Anchor && self.anchor.is_some() && !self.hug {
            anchor.w
        } else {
            roomw
        };
        let mut con = Constraints { max_w, ..Constraints::default() };
        // a given most is never more than the room
        let roomh = (room.h - 2.0 * margin * scale).max(1.0);
        con.max_h = if self.max_height > 0.0 { (self.max_height * scale).min(roomh) } else { roomh };
        if self.natural_width && width <= 0.0 && matches!(place, Place::Center | Place::Point) {
            // the width it would have with nothing to fill; then measured again at it,
            // for the height a wrapped text takes
            con.max_w = con.max_w.min((view.w - 2.0 * margin * scale).max(1.0));
            let mut free = con;
            free.max_w = UNBOUNDED;
            // A pixel over what it measured: a text laid out at exactly its own width
            // wrapped when the sums on the way down came out a hair under it -- a dialog
            // as wide as its title showed the title on two lines (controls audit
            // 2026-12-31).
            let own = measure(free).w.ceil() + 1.0;
            con.max_w = own.max(self.natural_min * scale).min(con.max_w);
        } else if width > 0.0 && !self.fixed_width {
            // the least it takes: a menu grows to its widest row, up to the room
            let mut free = con;
            free.max_w = UNBOUNDED;
            con.max_w = measure(free).w.max(width * scale).min(roomw.max(width * scale));
        }
        let want = measure(con);

        // how close to each edge it may come
        let margins = place != Place::Anchor || self.anchor_margins;
        let m = if margins { margin * scale } else { 0.0 };
        let side = |own: f32| {
            if !margins {
                0.0
            } else if own >= 0.0 {
                own * scale
            } else {
                m
            }
        };
        let (ml, mr, mt, mb) = (side(self.margin_left), side(self.margin_right), side(self.margin_top), side(self.margin_bottom));
        let inside = Rect::new(room.x + ml, room.y + mt, (room.w - ml - mr).max(1.0), (room.h - mt - mb).max(1.0));

        let w = if matches!(place, Place::Anchor | Place::Over | Place::Side) && self.fixed_width && width > 0.0 {
            con.max_w.min(inside.w)
        } else if place == Place::Anchor && !self.hug {
            want.w.max(con.max_w).min(inside.w)
        } else {
            want.w.min(con.max_w)
        };
        let h = want.h.min(con.max_h);

        let (mut px, mut py);
        match place {
            Place::Center => {
                px = view.x + (view.w - w) * 0.5;
                py = view.y + (view.h - h) * 0.5;
            }
            Place::Point => {
                px = view.x + self.x * scale;
                py = view.y + self.y * scale;
            }
            Place::Over => {
                px = self.over.x + (self.over.w - w) * 0.5;
                py = self.over.y + (self.over.h - h) * 0.5;
            }
            Place::Side => {
                // beside the popup the row is in, flipped when only the other side has
                // room; right to left the other way round
                let ov = self.overlap * scale;
                let after = beside.x + beside.w - ov;
                let before = beside.x - w + ov;
                px = if !rtl {
                    if after + w > inside.x + inside.w && before >= inside.x { before } else { after }
                } else if before < inside.x && after + w <= inside.x + inside.w {
                    after
                } else {
                    before
                };
                py = anchor.y - self.side_dy * scale;
            }
            Place::Anchor | Place::Fill => {
                let g = self.gap * scale;
                if self.over_anchor {
                    py = anchor.y;
                } else if self.prefer_above {
                    py = anchor.y - g - h;
                    if py < inside.y {
                        py = anchor.y + anchor.h + g;
                        if h > inside.y + inside.h - py {
                            py = inside.y + inside.h - h;
                        }
                    }
                } else {
                    py = anchor.y + anchor.h + g;
                    if h > inside.y + inside.h - py {
                        let above = anchor.y - g - inside.y;
                        py = if above >= h { anchor.y - g - h } else { inside.y + inside.h - h };
                    }
                }
                // Its leading edge on the anchor's -- the right-hand ones right to left for
                // one narrower or wider than its anchor (hug) -- or its middle over the
                // anchor's (center_on_anchor).
                px = if self.center_on_anchor {
                    anchor.x + (anchor.w - w) * 0.5
                } else if self.hug && rdil_text::i18n::is_rtl(&rdil_text::i18n::current_language()) {
                    anchor.x + anchor.w - w
                } else {
                    anchor.x
                };
            }
        }

        // inside the room less its margins, whichever way it was placed
        if px + w > inside.x + inside.w {
            px = inside.x + inside.w - w;
        }
        if py + h > inside.y + inside.h {
            py = inside.y + inside.h - h;
        }
        if px < inside.x {
            px = inside.x;
        }
        if py < inside.y {
            py = inside.y;
        }
        Rect::new(px, py, w, h)
    }

    /// Steps `shown` to `now`; true while it is still on its way.
    fn step_motion(&mut self, now: f64) -> bool {
        let dt = if self.moved_at < 0.0 { 0.0 } else { (now - self.moved_at).max(0.0) };
        self.moved_at = now;
        let ms = if self.open { self.enter_ms } else { self.exit_ms };
        let by = if ms > 0.0 { (dt * 1000.0) as f32 / ms } else { 1.0 };
        self.shown = if self.open { (self.shown + by).min(1.0) } else { (self.shown - by).max(0.0) };
        if self.open { self.shown < 1.0 } else { self.shown > 0.0 }
    }

    /// material2's curves: coming in the scale eases out (OutQuint) over the whole time
    /// and the opacity (OutCubic) over its first 150 ms; going, both ease out the other
    /// way. A plain fade takes the time.
    fn motion_alpha(&self) -> f32 {
        let k = self.shown.clamp(0.0, 1.0);
        if !self.open {
            return k * k * k;
        }
        let f = if self.enter_scale != 1.0 && self.enter_ms > 150.0 { (k * self.enter_ms / 150.0).min(1.0) } else { k };
        let u = 1.0 - f;
        1.0 - u * u * u
    }

    fn motion_scale(&self) -> f32 {
        let k = self.shown.clamp(0.0, 1.0);
        let v = if self.open { 1.0 - k } else { k };
        let e = if self.open { 1.0 - v * v * v * v * v } else { v * v * v * v * v };
        self.enter_scale + (1.0 - self.enter_scale) * e
    }

    /// The `shown` that, going the other way, has the opacity `a`: a reversal goes on from
    /// what is drawn.
    fn shown_for_alpha(&self, a: f32, opening: bool) -> f32 {
        let a = a.clamp(0.0, 1.0);
        if !opening {
            return a.cbrt();
        }
        let f = 1.0 - (1.0 - a).cbrt();
        if self.enter_scale != 1.0 && self.enter_ms > 150.0 { f * 150.0 / self.enter_ms } else { f }
    }

    /// Starts opening: false when it is open already.
    fn begin_open(&mut self) -> bool {
        if self.open {
            return false;
        }
        // Still going: it turns back from what is drawn. Otherwise it starts from
        // nothing on the first frame it is drawn in.
        if self.going {
            self.shown = if self.enter_ms > 0.0 { self.shown_for_alpha(self.motion_alpha(), true) } else { 1.0 };
        } else {
            self.shown = if self.enter_ms > 0.0 { 0.0 } else { 1.0 };
            self.moved_at = -1.0;
        }
        self.going = false;
        self.open = true;
        self.claimed = false;
        self.own_window = false;
        true
    }

    /// Starts closing; false when it was not open. Leaves `going` set when it is to stay
    /// on the overlay and fade out.
    fn begin_close(&mut self, windowed_host: bool) -> bool {
        if !self.open {
            return false;
        }
        let drawn = self.motion_alpha(); // still coming in: it goes back from what is drawn
        self.open = false;
        if self.shown < 1.0 {
            self.shown = self.shown_for_alpha(drawn, false);
        }
        self.going = self.exit_ms > 0.0 && self.shown > 0.0 && self.surface.is_none() && !self.windowed_by(windowed_host) && self.place != Place::Fill && self.content.is_some() && self.frame.w > 0.0;
        true
    }

    /// Whether a host shows it in a window of its own: one that is not the whole screen
    /// and not a Window's own layer, while a host says it can.
    fn windowed_by(&self, host: bool) -> bool {
        host && !self.own_window && self.place != Place::Fill
    }
}

/// A dimming popup's scrim: `color` with its alpha times `opacity`, or none when it does
/// not dim.
/// What a Popup, a Dialog and a Menu each say of how they stand over the screen and how
/// they may be closed -- modal, the scrim, closePolicy with the two older switches over it
/// -- written to `p`: as they open, and again when one of those changes while they are up.
/// One place for what the three each wrote out twice (controls review 2026-12-25c).
/// closePolicy's press bits are 1, 2, 4 and 8; Escape's is 16.
#[allow(clippy::too_many_arguments)]
pub fn policy(p: &mut Popup, modal: bool, scrim: Color, scrim_opacity: f64, dim: bool, close_on_press_outside: bool, close_on_escape: bool, close_policy: i32) {
    p.modal = modal;
    p.scrim = scrim_color(scrim, scrim_opacity, dim);
    p.dismiss_on_press = close_on_press_outside && (close_policy & 15) != 0;
    p.close_on_escape = close_on_escape && (close_policy & 16) != 0;
}

pub fn scrim_color(color: Color, opacity: f64, dim: bool) -> Color {
    if !dim {
        return Color::new(0);
    }
    let o = if opacity < 0.0 {
        0.0
    } else if opacity > 1.0 {
        1.0
    } else {
        opacity as f32
    };
    faded(color.u32(), o)
}

fn faded(k: u32, a: f32) -> Color {
    Color::new((k & 0x00FF_FFFF) | ((((k >> 24) as f32 * a + 0.5) as u32) << 24))
}

/// A desktop host that shows a popup -- a Menu, a ComboBox's list, a ToolTip, a Dialog --
/// in a window of its own rather than over the window it was opened from, so it can reach
/// past that window's edges as a native one does (DIL's PopupHost). Everything but a popup
/// that fills the screen: a Drawer, and a Window, which is window.rs's. Without one, every
/// popup is drawn over its window.
pub trait PopupHost {
    /// It is up and placed (frame(), in its opener's window): hand back the input session
    /// its own window's frames run with. The window is made and moved to where frame()
    /// says by the host, before it is drawn.
    fn open(&mut self, id: PopupId, p: &Popup) -> SessionId;
    /// It is going: the window goes with it.
    fn close(&mut self, id: PopupId, p: &Popup);
    /// The work area of the monitor the window of `session`'s frames is on, in that
    /// window's own pixels: what a popup opened from it may cover. With `at` (in those
    /// pixels), the monitor that rectangle is most on, or nearest to, instead.
    fn work_area(&self, session: SessionId, at: Option<Rect>) -> Option<Rect>;
    /// Whether its windows can be see-through: room round a popup for its shadow.
    fn see_through(&self) -> bool {
        true
    }
}

/// What the [`Cx`] holds for this module.
#[derive(Default)]
pub(crate) struct Popups {
    /// in the order they were made
    all: Vec<(PopupId, Popup)>,
    /// the overlay: what is shown, bottom first, in the order it was shown
    stack: Vec<PopupId>,
    made: u32,
    /// the popup each control keeps, by the control's root item ([`popup_for`])
    owned: Vec<(ItemId, PopupId)>,
    /// the host that gives popups windows of their own (R9)
    host: Option<Box<dyn PopupHost>>,
}

impl std::fmt::Debug for Popups {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Popups").field("stack", &self.stack).field("host", &self.host.is_some()).finish()
    }
}

impl Popups {
    fn get(&self, id: PopupId) -> Option<&Popup> {
        self.all.iter().find(|p| p.0 == id).map(|p| &p.1)
    }
    fn get_mut(&mut self, id: PopupId) -> Option<&mut Popup> {
        self.all.iter_mut().find(|p| p.0 == id).map(|p| &mut p.1)
    }
    fn show(&mut self, id: PopupId) {
        if !self.stack.contains(&id) {
            self.stack.push(id);
        }
    }
    fn hide(&mut self, id: PopupId) {
        rdil_core::vecmap::remove_all(&mut self.stack, id);
    }
    /// The open popup whose content is `root`.
    fn open_of(&self, root: ItemId) -> Option<PopupId> {
        self.all.iter().find(|p| p.1.open && p.1.content == Some(root)).map(|p| p.0)
    }
}

/// The host that shows popups in windows of their own (DIL's set_popup_host).
pub fn set_host(cx: &mut Cx, host: Option<Box<dyn PopupHost>>) {
    cx.popups.host = host;
}

pub fn has_host(cx: &Cx) -> bool {
    cx.popups.host.is_some()
}

fn host_see_through(cx: &Cx) -> bool {
    cx.popups.host.as_ref().is_some_and(|h| h.see_through())
}

fn windowed(cx: &Cx, p: &Popup) -> bool {
    p.windowed_by(cx.popups.host.is_some())
}

/// Its own window goes (the host is told), if it has one.
fn host_close(cx: &mut Cx, id: PopupId) {
    let Some(sf) = cx.popups.get(id).and_then(|p| p.surface) else { return };
    if let Some(mut h) = cx.popups.host.take() {
        if let Some(p) = cx.popups.get(id) {
            h.close(id, p);
        }
        cx.popups.host = Some(h);
    }
    if let Some(p) = cx.popups.get_mut(id) {
        p.was_surface = Some(sf);
        p.surface = None;
    }
}

/// Drawn only in the frames of `session`'s tree, from the start: a Window a desktop host
/// shows as a window of its own, whose frames run with an input session of their own.
pub fn claim(cx: &mut Cx, id: PopupId, session: SessionId) {
    if let Some(p) = cx.popups.get_mut(id) {
        p.claimed = true;
        p.session = session;
        p.own_window = true;
    }
}

/// The open popup whose own window's frames run with `session`.
fn window_popup(cx: &Cx, session: SessionId) -> Option<PopupId> {
    cx.popups.all.iter().find(|p| p.1.open && p.1.surface == Some(session)).map(|p| p.0)
}

/// The session of the frames a popup was opened from, given the session of its own
/// window's frames -- while it is open, or after it closed; None when `session` is no
/// popup's window (DIL's popup_owner_of_window).
pub fn owner_of_window(cx: &Cx, session: SessionId) -> Option<SessionId> {
    if session == SessionId::MAIN {
        return None;
    }
    cx.popups.all.iter().find(|p| p.1.surface == Some(session) || p.1.was_surface == Some(session)).map(|p| p.1.session)
}

/// Where the open layer holding `it` is drawn and where its keys arrive (DIL's
/// overlay::layer_of / Popup::tree): (surface, keys, own window).
pub fn layer_of(cx: &Cx, it: ItemId) -> Option<(SessionId, SessionId, bool)> {
    let top = top_of(&cx.tree, it);
    where_it_is(cx.popups.all.iter().map(|p| &p.1).find(|p| p.open && p.content == Some(top))?)
}

fn where_it_is(p: &Popup) -> Option<(SessionId, SessionId, bool)> {
    if !p.claimed {
        return None;
    }
    Some((p.surface.unwrap_or(p.session), p.session, p.own_window || p.surface.is_some()))
}

/// Whether a pass with `session` is one of the tree this popup belongs to. The first pass
/// after open() claims it: the tree whose handler opened it.
fn mine(cx: &mut Cx, id: PopupId, session: SessionId) -> bool {
    let Some(p) = cx.popups.get(id) else { return false };
    if !p.claimed {
        let at = p.anchor.or(p.origin);
        // in the tree of a layer -- a Window's content, a dialog's: it belongs where that
        // layer's keys arrive; opened from a popup with a window of its own: where that
        // one does
        let owner = match at.and_then(|a| layer_of(cx, a)) {
            Some((_, keys, _)) => keys,
            None => owner_of_window(cx, session).unwrap_or(session),
        };
        if let Some(p) = cx.popups.get_mut(id) {
            p.claimed = true;
            p.session = owner;
        }
    }
    cx.popups.get(id).is_some_and(|p| p.session == session)
}

fn mine_now(p: &Popup, session: SessionId) -> bool {
    !p.claimed || p.session == session
}

rdil_core::optional!(Popup);

/// Whether any popup was ever made: a host's windows for popups go from an app with none.
#[inline(always)]
pub fn used() -> bool {
    <Popup as rdil_core::used::Optional>::used().on()
}

/// A new popup of the context's, shut.
pub fn create(cx: &mut Cx) -> PopupId {
    <Popup as rdil_core::used::Optional>::used().set();
    cx.popups.made += 1;
    let id = PopupId(cx.popups.made);
    cx.popups.all.push((id, Popup::default()));
    id
}

/// Its control is going away.
pub fn destroy(cx: &mut Cx, id: PopupId) {
    host_close(cx, id);
    cx.popups.hide(id);
    cx.popups.all.retain(|p| p.0 != id);
    cx.popups.owned.retain(|o| o.1 != id);
}

/// The popup belonging to a control (DIL's `dil::popup_for(&self)`): a control keeps no
/// member of its own, so its popup is kept here, found by the control's root item (D42,
/// D59; DIL: by its address). Made on first use; [`popup_drop`] lets it go when the
/// control does.
pub fn popup_for(cx: &mut Cx, owner: ItemId) -> PopupId {
    if let Some(o) = cx.popups.owned.iter().find(|o| o.0 == owner) {
        return o.1;
    }
    let id = create(cx);
    cx.popups.owned.push((owner, id));
    id
}

/// The same, to set its fields in one go: `popup_of(cx, me).modal = true`.
pub fn popup_of(cx: &mut Cx, owner: ItemId) -> &mut Popup {
    let id = popup_for(cx, owner);
    match cx.popups.get_mut(id) {
        Some(p) => p,
        None => unreachable!("a popup just made"),
    }
}

/// Whether a control's popup is open, without making one (a Navigator's popup route).
pub fn popup_open_of(cx: &Cx, owner: ItemId) -> bool {
    cx.popups.owned.iter().find(|o| o.0 == owner).and_then(|o| cx.popups.get(o.1)).is_some_and(Popup::opened)
}

/// Closes a control's popup as Back would, if it has one open.
pub fn close_popup_of(cx: &mut Cx, d: Dispatch<'_>, owner: ItemId) {
    if let Some(id) = cx.popups.owned.iter().find(|o| o.0 == owner).map(|o| o.1) {
        close(cx, d, id);
    }
}

/// The control is going: its popup with it (shut at once, telling nobody).
pub fn popup_drop(cx: &mut Cx, owner: ItemId) {
    if let Some(at) = cx.popups.owned.iter().position(|o| o.0 == owner) {
        let id = cx.popups.owned.remove(at).1;
        destroy(cx, id);
    }
}

pub fn get(cx: &Cx, id: PopupId) -> Option<&Popup> {
    cx.popups.get(id)
}

/// The popup, to set its fields.
pub fn get_mut(cx: &mut Cx, id: PopupId) -> Option<&mut Popup> {
    cx.popups.get_mut(id)
}

pub fn open(cx: &mut Cx, id: PopupId) {
    if cx.popups.get_mut(id).is_some_and(Popup::begin_open) {
        cx.popups.show(id);
        cx.tree.want_next_frame();
    }
}

/// What is inside a popup that closes is not ticked again, so an editor with the focus is
/// told to let go.
fn blur_tree(cx: &mut Cx, d: Dispatch<'_>, it: ItemId, depth: i32) {
    if depth > 64 {
        return;
    }
    crate::textinput::blur(cx, &mut *d, it);
    // by index: what blur says may create into this very container
    let mut i = 0;
    while let Some(k) = cx.tree.child_at(it, i) {
        blur_tree(cx, &mut *d, k, depth + 1);
        i += 1;
    }
}

fn top_of(tree: &Tree, mut it: ItemId) -> ItemId {
    while let Some(p) = tree.get(it).and_then(|n| n.parent) {
        it = p;
    }
    it
}

/// Whether `it` is `root` or anywhere inside it.
fn inside(tree: &Tree, it: ItemId, root: ItemId) -> bool {
    let mut at = Some(it);
    while let Some(i) = at {
        if i == root {
            return true;
        }
        at = tree.get(i).and_then(|n| n.parent);
    }
    false
}

pub fn close(cx: &mut Cx, d: Dispatch<'_>, id: PopupId) {
    let host = cx.popups.host.is_some();
    let Some(p) = cx.popups.get_mut(id) else { return };
    if !p.begin_close(host) {
        return;
    }
    let (going, content) = (p.going, p.content);
    if !going {
        cx.popups.hide(id);
    }
    // one in a window of its own goes now, with its window
    host_close(cx, id);
    if let Some(content) = content {
        blur_tree(cx, &mut *d, content, 0);
        // What was opened from inside it goes with it, each saying so.
        let ids: Vec<PopupId> = cx.popups.all.iter().map(|p| p.0).collect();
        for other in ids {
            let nested = cx.popups.get(other).is_some_and(|p| p.open && p.anchor.is_some_and(|a| inside(&cx.tree, a, content)));
            if nested {
                dismiss(cx, &mut *d, other);
            }
        }
    }
    cx.tree.want_next_frame();
}

/// Closes it and says so, as a press outside does.
fn dismiss(cx: &mut Cx, d: Dispatch<'_>, id: PopupId) {
    let said = cx.popups.get(id).and_then(|p| p.on_dismiss);
    close(cx, &mut *d, id);
    fire(cx, d, said, Args::None);
}

pub fn any_open(cx: &Cx) -> bool {
    cx.popups.all.iter().any(|p| p.1.open)
}

/// Where the topmost open one was last drawn; empty when none is open.
pub fn top_frame(cx: &Cx) -> Rect {
    cx.popups.stack.iter().rev().filter_map(|&id| cx.popups.get(id)).find(|p| p.open).map_or_else(Rect::default, |p| p.frame)
}

/// Back's and Escape's answer: closes the topmost one and says whether there was one.
pub fn close_top(cx: &mut Cx, d: Dispatch<'_>) -> bool {
    // top down as they are stacked on screen
    let stack = cx.popups.stack.clone();
    for id in stack.into_iter().rev() {
        let Some(p) = cx.popups.get(id).filter(|p| p.open) else { continue };
        // Another window's: its keys do not arrive here. And a Window shown as a window
        // of its own is closed by its close button, never by Escape.
        if let Some((surface, keys, own)) = where_it_is(p)
            && (keys != cx.tree.session() || (own && surface == keys))
        {
            continue;
        }
        // One that does not close on Escape still takes the key when it is modal. One
        // that is neither is walked past: a shut drawer's edge strip must not hide a
        // popup beneath it.
        if !p.close_on_escape {
            // Told, it takes the key, modal or not (on_back).
            if let Some(said) = p.on_back {
                fire(cx, &mut *d, Some(said), Args::None);
                return true;
            }
            if p.modal {
                return true;
            }
            continue;
        }
        dismiss(cx, d, id);
        return true;
    }
    false
}

/// Closes the open one `item` is drawn in, whatever its closePolicy.
pub fn close_holding(cx: &mut Cx, d: Dispatch<'_>, item: ItemId) -> bool {
    let Some(id) = cx.popups.open_of(top_of(&cx.tree, item)) else { return false };
    dismiss(cx, d, id);
    true
}

/// The same, and with it every popup a cascade of them was opened from.
pub fn close_chain(cx: &mut Cx, d: Dispatch<'_>, item: ItemId) -> bool {
    let Some(mut id) = cx.popups.open_of(top_of(&cx.tree, item)) else { return false };
    for _ in 0..16 {
        let Some(anchor) = cx.popups.get(id).filter(|p| p.cascaded).and_then(|p| p.anchor) else { break };
        let Some(up) = cx.popups.open_of(top_of(&cx.tree, anchor)) else { break };
        id = up;
    }
    dismiss(cx, d, id);
    true
}

fn cascade_in(cx: &Cx, id: PopupId, root: ItemId) -> bool {
    cx.popups.get(id).is_some_and(|p| p.open && p.cascaded && p.anchor.is_some_and(|a| inside(&cx.tree, a, root)))
}

/// Closes the cascaded popups whose anchor is `root` or inside it.
pub fn close_cascades_in(cx: &mut Cx, d: Dispatch<'_>, root: ItemId) {
    let ids: Vec<PopupId> = cx.popups.all.iter().map(|p| p.0).collect();
    for id in ids {
        if cascade_in(cx, id, root) {
            dismiss(cx, &mut *d, id);
        }
    }
}

pub fn cascade_open_in(cx: &Cx, root: ItemId) -> bool {
    cx.popups.all.iter().any(|p| cascade_in(cx, p.0, root))
}

/// A cascaded popup is going: the popup it was opened from, when still up, takes the
/// keyboard back.
pub fn refocus_opener(cx: &mut Cx, id: PopupId) {
    let Some(anchor) = cx.popups.get(id).filter(|p| p.cascaded).and_then(|p| p.anchor) else { return };
    let Some(up) = cx.popups.open_of(top_of(&cx.tree, anchor)) else { return };
    if let Some(content) = cx.popups.get(up).and_then(|p| p.content) {
        cx.tree.force_active_focus(content);
    }
}

/// DIL's `dil::overlay`, for the popups.
pub mod overlay {
    use super::*;

    /// A popup is a tree of its own: it takes the language's mirroring, as a screen's
    /// root does.
    fn take_language_mirror(cx: &mut Cx, content: ItemId) {
        let rtl = rdil_text::i18n::is_rtl(&rdil_text::i18n::current_language());
        if let Some(n) = cx.tree.get_mut(content) {
            n.resolve_mirror(false, false);
            n.apply_language_mirror_default(rtl);
        }
    }

    /// Where it goes now, and its content arranged there.
    fn place_content(cx: &mut Cx, c: &Ctx, id: PopupId, content: ItemId, d: Dispatch<'_>) {
        let Some(p) = cx.popups.get(id).cloned() else { return };
        let frame = if p.place == Place::Fill {
            // the whole screen, and what is in it puts itself where it belongs
            c.bounds
        } else {
            let drawn = |cx: &Cx, it: ItemId| cx.tree.drawn(it, cx.tree.frame(it));
            let anchor = p.anchor.map_or(c.bounds, |a| drawn(cx, a));
            let beside = p.anchor.map_or(anchor, |a| drawn(cx, top_of(&cx.tree, a)));
            let around = Around {
                scale: if c.scale > 0.0 { c.scale } else { 1.0 },
                bounds: c.bounds,
                view: c.bounds,
                anchor,
                beside,
                rtl: rdil_text::i18n::is_rtl(&rdil_text::i18n::current_language()),
            };
            p.where_to(&around, &mut |con| cx.tree.measure(content, c, con))
        };
        if let Some(p) = cx.popups.get_mut(id) {
            p.frame = frame;
        }
        Tree::arrange_to(cx, content, c, frame, d);
    }

    /// How far anything under `it` paints past `box`, px (DIL's past_box).
    fn past_box(cx: &Cx, it: ItemId, b: Rect, scale: f32, depth: i32) -> f32 {
        let Some(n) = cx.tree.get(it) else { return 0.0 };
        if !n.visible || depth > 6 {
            return 0.0;
        }
        let mut most = 0.0f32;
        // what it paints past its frame itself (a glow, a shadow), or a layer does
        let own = match cx.tree.effect_item(it) {
            Some(crate::layer::EffectItem::Glow(g)) => g.paint_outset(n.frame, n.visible),
            // (an inset shadow stays inside the box, but for its edge's soft pixel)
            Some(crate::layer::EffectItem::Shadow(s)) if n.visible && s.color.opaque() && s.inset => 1.0,
            Some(crate::layer::EffectItem::Shadow(s)) if n.visible && s.color.opaque() => {
                1.5 * (if s.blur < 0.0 { 30.0 } else { s.blur }) + s.spread.max(0.0) + s.offset_x.abs().max(s.offset_y.abs()) + 3.0
            }
            _ => 0.0,
        };
        let o = own.max(cx.tree.layer(it).filter(|l| l.enabled).map_or(0.0, |l| l.spread(scale)));
        if o > 0.0 {
            let f = n.frame;
            most = most.max(b.x - (f.x - o)).max(b.y - (f.y - o)).max(f.x + f.w + o - (b.x + b.w)).max(f.y + f.h + o - (b.y + b.h));
        }
        // not below something that cuts what it holds
        if !cx.tree.clips(it) {
            let mut i = 0;
            while let Some(k) = cx.tree.child_at(it, i) {
                most = most.max(past_box(cx, k, b, scale, depth + 1));
                i += 1;
            }
        }
        most
    }

    /// The see-through room its window keeps round it, px.
    fn wanted_pad(cx: &Cx, c: &Ctx, p: &Popup) -> f32 {
        const SHADOW_ROOM: f32 = 24.0;
        const SHADOW_ROOM_MOST: f32 = 160.0;
        if !host_see_through(cx) {
            return 0.0;
        }
        let sc = if c.scale > 0.0 { c.scale } else { 1.0 };
        ((SHADOW_ROOM * sc).max(p.paints_past.ceil()).min(SHADOW_ROOM_MOST * sc) + 0.5).floor()
    }

    fn around(cx: &Cx, c: &Ctx, p: &Popup, bounds: Rect) -> Around {
        let drawn = |it: ItemId| {
            let mut a = cx.tree.drawn(it, cx.tree.frame(it));
            // an anchor inside a popup that has a window of its own is where that
            // window's content put it: in this one's coordinates, where that window is
            if cx.popups.host.is_some()
                && let Some((surface, keys, own)) = layer_of(cx, top_of(&cx.tree, it))
                && own
                && surface != keys
                && let Some(w) = window_popup(cx, surface).and_then(|w| cx.popups.get(w))
            {
                a.x += w.frame.x - w.window_pad;
                a.y += w.frame.y - w.window_pad;
            }
            a
        };
        let anchor = p.anchor.map_or(c.bounds, drawn);
        let beside = p.anchor.map_or(anchor, |a| drawn(top_of(&cx.tree, a)));
        Around { scale: if c.scale > 0.0 { c.scale } else { 1.0 }, bounds, view: c.bounds, anchor, beside, rtl: rdil_text::i18n::is_rtl(&rdil_text::i18n::current_language()) }
    }

    /// A popup with a window of its own, in a pass of the frames that opened it: where the
    /// window goes, and the window asked for the first time.
    fn place_window(cx: &mut Cx, c: &Ctx, id: PopupId, content: ItemId, d: Dispatch<'_>) {
        let Some(p) = cx.popups.get(id).cloned() else { return };
        // it may cover the monitor, not only the window it came from
        let room = cx.popups.host.as_ref().and_then(|h| h.work_area(p.session, None)).filter(|w| w.w > 0.0 && w.h > 0.0).unwrap_or(c.bounds);
        let measure = |cx: &mut Cx, a: &Around| p.where_to(a, &mut |con| cx.tree.measure(content, c, con));
        let a = around(cx, c, &p, room);
        let mut f = measure(cx, &a);
        // the monitor where it opens, when it has as much room there
        if p.own_monitor {
            let scale = if c.scale > 0.0 { c.scale } else { 1.0 };
            let from = match p.place {
                Place::Anchor | Place::Side => a.anchor,
                Place::Point => Rect::new(c.bounds.x + p.x * scale, c.bounds.y + p.y * scale, 1.0, 1.0),
                Place::Over => p.over,
                _ => c.bounds,
            };
            if let Some(there) = cx.popups.host.as_ref().and_then(|h| h.work_area(p.session, Some(from))).filter(|t| t.w > 0.0 && t.h > 0.0 && *t != room) {
                let a2 = around(cx, c, &p, there);
                let g = measure(cx, &a2);
                if g.w >= f.w - 0.5 && g.h >= f.h - 0.5 && g.x >= there.x - 0.5 && g.y >= there.y - 0.5 && g.x + g.w <= there.x + there.w + 0.5 && g.y + g.h <= there.y + there.h + 0.5 {
                    f = g;
                }
            }
        }
        // whole pixels: the window it goes in has no half ones
        f = Rect::new((f.x + 0.5).floor(), (f.y + 0.5).floor(), f.w.ceil().max(1.0), f.h.ceil().max(1.0));
        // not yet in a window: what it throws round itself, measured now, so its window is
        // made with the room it needs
        if p.surface.is_none() {
            let dpad = wanted_pad(cx, c, &p);
            let b = Rect::new(dpad, dpad, f.w, f.h);
            take_language_mirror(cx, content);
            Tree::arrange_to(cx, content, c, b, &mut *d);
            let past = past_box(cx, content, b, c.scale, 0);
            if let Some(q) = cx.popups.get_mut(id) {
                q.paints_past = past;
            }
        }
        let pad = cx.popups.get(id).map_or(0.0, |q| wanted_pad(cx, c, q));
        if let Some(q) = cx.popups.get_mut(id)
            && (f != q.frame || pad != q.window_pad)
        {
            q.frame = f;
            q.window_pad = pad;
            cx.tree.bump_content_revision();
            cx.tree.want_next_frame();
        }
        if cx.popups.get(id).is_some_and(|q| q.surface.is_none())
            && let Some(mut h) = cx.popups.host.take()
        {
            let s = cx.popups.get(id).map(|q| h.open(id, q));
            cx.popups.host = Some(h);
            if let (Some(s), Some(q)) = (s, cx.popups.get_mut(id)) {
                q.surface = Some(s);
            }
            cx.tree.want_next_frame();
        }
    }

    /// A popup placed beside an element that is no longer shown -- its page turned under
    /// it by a timer or a reply, its box hidden -- goes, as a press outside would have
    /// sent it: it stayed up over nothing (controls audit 2027-01-01f; DIL's
    /// close_orphans(), which its frame tasks run).
    fn close_orphans(cx: &mut Cx, d: Dispatch<'_>) {
        let gone: Vec<PopupId> = cx
            .popups
            .stack
            .iter()
            .copied()
            .filter(|&id| cx.popups.get(id).is_some_and(|p| p.open && p.anchor.is_some_and(|a| !cx.tree.effective_visible(a))))
            .collect();
        for id in gone {
            // Still up: one before it may have taken it along (a submenu with its menu).
            if cx.popups.get(id).is_some_and(|p| p.open) {
                dismiss(cx, &mut *d, id);
            }
        }
    }

    /// A component's own layout, done: every popup places what it shows.
    pub fn layout(cx: &mut Cx, c: &Ctx, d: Dispatch<'_>) {
        close_orphans(cx, &mut *d);
        for id in cx.popups.stack.clone() {
            let Some(p) = cx.popups.get(id).filter(|p| p.open) else { continue };
            let Some(content) = p.content else { continue };
            let screen = p.screen;
            take_language_mirror(cx, content);
            let here = mine(cx, id, c.session);
            if cx.popups.get(id).is_some_and(|p| windowed(cx, p)) {
                if here {
                    place_window(cx, c, id, content, &mut *d);
                } else if let Some(p) = cx.popups.get(id).filter(|p| p.surface == Some(c.session)) {
                    let b = Rect::new(p.window_pad, p.window_pad, p.frame.w, p.frame.h);
                    Tree::arrange_to(cx, content, c, b, &mut *d);
                }
                continue;
            }
            if !here {
                continue;
            }
            // Laying out in bounds that are not the ones this is drawn in -- the preview
            // panel beside the screen, or the frame the window changed size in -- is not
            // asking: the paint places it, sees it moved, and says so.
            if screen.w > 0.0 && c.bounds != screen {
                continue;
            }
            place_content(cx, c, id, content, &mut *d);
        }
    }

    fn draw_scrim(dl: &mut DrawList, bounds: Rect, color: Color) {
        dl.add_rect_filled(bounds.tl(), bounds.br(), color.u32(), Corners::new(0.0, 0.0, 0.0, 0.0), Flush::default());
    }

    /// The content ticked and drawn, faded and grown about `p.frame` as far as `p` is in.
    fn draw_content(cx: &mut Cx, c: &Ctx, dl: &mut DrawList, p: &Popup, content: ItemId, moves: bool, d: Dispatch<'_>) {
        let (mut xf, mut op) = (false, false);
        if moves && !(p.open && p.shown >= 1.0) {
            if p.enter_scale != 1.0 && p.frame.w > 0.0 {
                let s = p.motion_scale();
                let (mx, my) = (p.frame.x + p.frame.w * 0.5, p.frame.y + p.frame.h * 0.5);
                dl.push_transform(&(Mat2D::translate(mx, my) * Mat2D::scaling(s, s) * Mat2D::translate(-mx, -my)));
                xf = true;
            }
            dl.push_opacity(p.motion_alpha());
            op = true;
        }
        crate::item::tick(cx, content, c, &mut *d); // its own scrolling, and anything animating
        Tree::render(cx, content, c, dl, d);
        if op {
            dl.pop_opacity();
        }
        if xf {
            dl.pop_transform();
        }
    }

    fn paint_one(cx: &mut Cx, c: &Ctx, dl: &mut DrawList, id: PopupId, d: Dispatch<'_>) {
        let Some(p) = cx.popups.get(id) else { return };
        let Some(content) = p.content else { return };
        if p.going {
            if !mine(cx, id, c.session) {
                return;
            }
            // closed, fading out where it was: drawn, and nothing else
            let Some(p) = cx.popups.get_mut(id) else { return };
            if !p.step_motion(c.time) {
                p.going = false;
                p.shown = 0.0;
                p.moved_at = -1.0;
                cx.popups.hide(id);
                return;
            }
            let p = p.clone();
            cx.tree.want_next_frame();
            if p.scrim.opaque() {
                draw_scrim(dl, c.bounds, faded(p.scrim.u32(), p.motion_alpha()));
            }
            draw_content(cx, c, dl, &p, content, true, d);
            return;
        }
        if !p.open {
            return;
        }
        if windowed(cx, p) {
            // its opener's frame dims what it covers; its own window's frame draws it
            if mine(cx, id, c.session) {
                let p = cx.popups.get(id).cloned().expect("there");
                if p.surface.is_none() || wanted_pad(cx, c, &p) != p.window_pad {
                    place_window(cx, c, id, content, &mut *d);
                }
                if p.scrim.opaque() {
                    draw_scrim(dl, c.bounds, p.scrim);
                }
                return;
            }
            let Some(p) = cx.popups.get(id).cloned() else { return };
            if p.surface != Some(c.session) {
                return;
            }
            take_language_mirror(cx, content);
            let b = Rect::new(p.window_pad, p.window_pad, p.frame.w, p.frame.h);
            Tree::arrange_to(cx, content, c, b, &mut *d);
            // what it throws round itself, now that it is laid out: the room its window
            // needs (place_window(), in the opener's next frame)
            let past = past_box(cx, content, b, c.scale, 0);
            let Some(q) = cx.popups.get_mut(id) else { return };
            let grew = past != q.paints_past;
            q.paints_past = past;
            // coming in, in its own window: it grows inside it, never past it
            let coming = q.step_motion(c.time);
            let q = q.clone();
            if grew || coming {
                cx.tree.want_next_frame();
            }
            let mut drawn = q.clone();
            drawn.frame = b;
            let moves = q.enter_scale <= 1.0;
            let off = !host_see_through(cx);
            let was = crate::glow::glows_off();
            if off {
                crate::glow::set_glows_off(true);
            }
            draw_content(cx, c, dl, &drawn, content, moves, d);
            crate::glow::set_glows_off(was);
            return;
        }
        if !mine(cx, id, c.session) {
            return;
        }
        let Some(p) = cx.popups.get(id) else { return };
        let before = p.frame;
        if let Some(p) = cx.popups.get_mut(id) {
            p.screen = c.bounds;
        }
        place_content(cx, c, id, content, &mut *d);
        let Some(p) = cx.popups.get_mut(id) else { return };
        // What reads where it ended up is told in the next frame: this is the first that
        // knew, or it moved.
        let moved = p.frame != before;
        // coming in (a Drawer moves itself, and is left alone)
        let moves = p.place != Place::Fill;
        let coming = moves && p.step_motion(c.time);
        let p = p.clone();
        if moved {
            cx.tree.bump_content_revision();
        }
        if moved || coming {
            cx.tree.want_next_frame();
        }
        if p.scrim.opaque() {
            // faded as the popup is, not grown with it
            let a = if !moves || p.shown >= 1.0 { 1.0 } else { p.motion_alpha() };
            draw_scrim(dl, c.bounds, if a >= 1.0 { p.scrim } else { faded(p.scrim.u32(), a) });
        }
        draw_content(cx, c, dl, &p, content, moves, d);
    }

    /// After the component has painted.
    pub fn paint(cx: &mut Cx, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        if cx.popups.stack.is_empty() {
            crate::toast::paint(cx, c, dl);
            crate::inspect::paint(cx, c, dl);
            return;
        }
        let b = c.bounds;
        dl.push_clip(ClipRect { x0: b.x, y0: b.y, x1: b.x + b.w, y1: b.y + b.h }, false);
        for id in cx.popups.stack.clone() {
            paint_one(cx, c, dl, id, &mut *d);
        }
        // the handles and bars of editors in what is open, over all of it
        for content in contents(cx).collect::<Vec<_>>() {
            cx.tree.paint_text_touch(content, dl);
        }
        dl.pop_clip();
        // a toast over all of it, as dil::end() draws it
        crate::toast::paint(cx, c, dl);
        // the live inspector's outline over everything (a debug build's)
        crate::inspect::paint(cx, c, dl);
    }

    /// The popups drawn in this pass's session, and no toast: a window of its own's frame
    /// (DIL's frames with app_screen false).
    pub fn paint_layers(cx: &mut Cx, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        if cx.popups.stack.is_empty() {
            return;
        }
        let b = c.bounds;
        dl.push_clip(ClipRect { x0: b.x, y0: b.y, x1: b.x + b.w, y1: b.y + b.h }, false);
        for id in cx.popups.stack.clone() {
            paint_one(cx, c, dl, id, &mut *d);
        }
        for content in contents(cx).collect::<Vec<_>>() {
            cx.tree.paint_text_touch(content, dl);
        }
        dl.pop_clip();
    }

    /// What is open, bottom first.
    pub fn contents(cx: &Cx) -> impl Iterator<Item = ItemId> + '_ {
        cx.popups.stack.iter().filter_map(|&id| cx.popups.get(id)).filter(|p| p.open).filter_map(|p| p.content)
    }

    /// Whether `p` is on this popup, whether or not anything of it listens there. Not a
    /// layer that fills the screen: a Drawer's is up all the time to hear its edge. In a
    /// window of its own what is under it is another window's to hear.
    fn covered(cx: &Cx, p: &Popup, at: Vec2) -> bool {
        p.open && p.content.is_some() && !p.passive && p.place != Place::Fill && !windowed(cx, p) && mine_now(p, cx.tree.session()) && p.frame.contains(at)
    }

    /// Whether it keeps a press at `at` from what is under it. A Window's window is a
    /// window, not a layer over the one it came from: its modality is the host's to give.
    fn blocking(cx: &Cx, p: &Popup, at: Vec2) -> bool {
        (p.open && p.modal && !p.own_window && mine_now(p, cx.tree.session())) || covered(cx, p, at)
    }

    /// The handlers under `at`, topmost popup first, appended to `out`, in the session of
    /// the frame being routed. Says the place in the stack of the topmost popup that gave
    /// one.
    pub fn hit(cx: &Cx, at: Vec2, out: &mut Vec<HandlerId>) -> Option<usize> {
        let session = cx.tree.session();
        let mut top = None;
        for (i, &id) in cx.popups.stack.iter().enumerate().rev() {
            let Some(p) = cx.popups.get(id) else { continue };
            let had = out.len();
            if p.open && !p.passive && let Some(content) = p.content {
                if windowed(cx, p) {
                    let d = p.window_pad;
                    if p.surface == Some(session) && Rect::new(d, d, p.frame.w, p.frame.h).contains(at) {
                        cx.tree.hit_at(content, at, out);
                    }
                } else if mine_now(p, session) && p.frame.contains(at) {
                    cx.tree.hit_at(content, at, out);
                }
            }
            if out.len() > had && top.is_none() {
                top = Some(i);
            }
            // what a popup keeps from the tree it keeps from those under it too
            if blocking(cx, p, at) {
                break;
            }
        }
        top
    }

    /// Whether any popup keeps the press from the tree beneath.
    pub fn blocks(cx: &Cx, at: Vec2) -> bool {
        cx.popups.stack.iter().filter_map(|&id| cx.popups.get(id)).any(|p| blocking(cx, p, at))
    }

    fn anchor_at(cx: &Cx, p: &Popup, at: Vec2) -> bool {
        p.anchor.is_some_and(|a| cx.tree.get(a).is_some_and(|n| n.laid_out()) && cx.tree.frame(a).contains(cx.tree.to_local(a, at)))
    }

    /// Whether `content` opened `p`, or a popup that did, and so on up: a combo box's
    /// list in a dialog, a submenu of a menu.
    fn opened_from(cx: &Cx, mut p: Option<PopupId>, content: Option<ItemId>) -> bool {
        let Some(content) = content else { return false };
        for _ in 0..16 {
            let Some(from) = p.and_then(|q| cx.popups.get(q)).and_then(|q| q.anchor).map(|a| top_of(&cx.tree, a)) else { return false };
            if from == content {
                return true;
            }
            p = cx.popups.open_of(from);
        }
        false
    }

    /// One popup told of a press it did not take; true when the press is spent on the
    /// closing.
    fn told(cx: &mut Cx, at: Vec2, id: PopupId, d: Dispatch<'_>) -> bool {
        let session = cx.tree.session();
        let Some(p) = cx.popups.get(id) else { return false };
        if !p.open || !p.dismiss_on_press {
            return false;
        }
        // a cascading submenu pressed on the row it hangs from stays up
        if p.cascaded && anchor_at(cx, p, at) {
            return false;
        }
        if windowed(cx, p) {
            let _ = mine(cx, id, session);
            let p = cx.popups.get(id).cloned().expect("there");
            // in its own window: inside it, on nothing that listens, is not elsewhere
            if p.surface == Some(session) {
                let dpad = p.window_pad;
                if Rect::new(dpad, dpad, p.frame.w, p.frame.h).contains(at) {
                    return false;
                }
                dismiss(cx, d, id);
                return false;
            }
            // in another window of the app altogether: elsewhere, unless what the press
            // lands on there was opened from this one
            if session != p.session {
                if opened_from(cx, window_popup(cx, session), p.content) {
                    return false;
                }
                dismiss(cx, d, id);
                return false;
            }
        } else {
            if !mine(cx, id, session) {
                return false;
            }
            // inside it, on nothing that listens, is not elsewhere
            if cx.popups.get(id).is_some_and(|p| p.frame.contains(at)) {
                return false;
            }
        }
        let Some(p) = cx.popups.get(id) else { return false };
        // on the control it was opened from, the press is the closing and nothing else
        let spent = p.swallow_anchor_press && anchor_at(cx, p, at);
        dismiss(cx, d, id);
        spent
    }

    /// Tells the popups from `from` up in the stack of a press none of them took, and says
    /// whether one spent it.
    fn tell_from(cx: &mut Cx, at: Vec2, from: usize, d: Dispatch<'_>) -> bool {
        let mut spent = false;
        for id in cx.popups.stack.clone().into_iter().skip(from) {
            spent |= told(cx, at, id, &mut *d);
        }
        spent
    }

    pub fn pressed_elsewhere(cx: &mut Cx, at: Vec2, d: Dispatch<'_>) -> bool {
        // a press on a popup's own surface is not outside those under it
        let from = cx.popups.stack.iter().rposition(|&id| cx.popups.get(id).is_some_and(|p| covered(cx, p, at))).map_or(0, |i| i + 1);
        tell_from(cx, at, from, d)
    }

    /// ...told only to those above place `layer`, which took the press.
    pub fn pressed_elsewhere_above(cx: &mut Cx, at: Vec2, layer: usize, d: Dispatch<'_>) -> bool {
        tell_from(cx, at, layer + 1, d)
    }

    /// The Window this frame's session draws (DIL's overlay::window_root): its layer's
    /// content, which its keys and its Shortcuts belong to, as WindowShortcut has
    /// them. None in the app's own window.
    pub fn window_root(cx: &Cx) -> Option<ItemId> {
        let session = cx.tree.session();
        cx.popups.all.iter().map(|p| &p.1).find(|p| p.own_window && p.claimed && p.session == session).and_then(|p| p.content)
    }

    /// The content of the topmost popup with something focused, or None when keys belong
    /// to the screen.
    pub fn key_root(cx: &Cx) -> Option<ItemId> {
        let session = cx.tree.session();
        cx.popups.stack.iter().rev().filter_map(|&id| cx.popups.get(id)).filter(|p| p.open && p.takes_keys && mine_now(p, session)).find_map(|p| p.content.filter(|&c| p.own_window || cx.tree.active_focus_item(c).is_some()))
    }

    /// Closes every menu-like popup shown in a window of its own that a press elsewhere
    /// would close, telling each: what a desktop host does when the app loses the
    /// foreground, or its window is moved or pressed on outside its client area.
    pub fn dismiss_windows(cx: &mut Cx, d: Dispatch<'_>) {
        for id in cx.popups.stack.clone().into_iter().rev() {
            let go = cx.popups.get(id).is_some_and(|p| p.open && p.surface.is_some() && p.dismiss_on_press && p.menu_like);
            if go {
                dismiss(cx, &mut *d, id);
            }
        }
    }

    /// The open layers a screen reader is shown with the page at `root` (DIL's
    /// overlay::a11y_layers, Popup::a11y_tree): each open popup's content, bottom to top,
    /// opened from inside `root` or from a layer below -- another window's are its own.
    /// (Popups in windows of their own, which a host gives a tree of their own, come with
    /// the hosts: none is in a window of its own here, so none is shifted.)
    pub fn a11y_layers(cx: &Cx, root: ItemId) -> Vec<crate::a11y::Layer> {
        let within = |it: Option<ItemId>, tree: ItemId| {
            let mut at = it;
            while let Some(i) = at {
                if i == tree {
                    return true;
                }
                at = cx.tree.get(i).and_then(|n| n.parent);
            }
            false
        };
        let mut out: Vec<crate::a11y::Layer> = Vec::new();
        for &id in &cx.popups.stack {
            let Some(p) = cx.popups.get(id).filter(|p| p.open) else { continue };
            let Some(tree) = p.content else { continue };
            let opener = p.origin.or(p.anchor);
            let mine = within(opener, root) || out.iter().any(|below| within(opener, below.tree));
            if mine {
                out.push(crate::a11y::Layer { layer: u64::from(id.0) + 1, tree, modal: p.modal, shift: Vec2::default(), opener });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn around() -> Around {
        let anchor = Rect::new(20.0, 100.0, 80.0, 30.0);
        Around { scale: 1.0, bounds: Rect::new(0.0, 0.0, 400.0, 600.0), view: Rect::new(0.0, 0.0, 400.0, 600.0), anchor, beside: anchor, rtl: false }
    }

    /// Content that wants `w` by `h` and takes no more than it is given.
    fn wants(w: f32, h: f32) -> impl FnMut(Constraints) -> Size {
        move |c| Size { w: w.min(c.max_w), h: h.min(c.max_h) }
    }

    fn item() -> ItemId {
        Cx::manual().tree.create(crate::item::Kind::Item(crate::Container::default()))
    }

    fn anchored() -> Popup {
        Popup { anchor: Some(item()), ..Popup::default() }
    }

    #[test]
    fn a_list_goes_under_its_box_or_above_it() {
        let p = anchored();
        let mut a = around();
        assert_eq!(p.where_to(&a, &mut wants(50.0, 100.0)), Rect::new(20.0, 134.0, 80.0, 100.0));
        a.anchor.y = 550.0;
        assert_eq!(p.where_to(&a, &mut wants(50.0, 100.0)).y, 446.0);
        let tip = Popup { prefer_above: true, hug: true, ..anchored() };
        assert_eq!(tip.where_to(&around(), &mut wants(50.0, 20.0)), Rect::new(20.0, 76.0, 50.0, 20.0));
    }

    #[test]
    fn centred_and_pointed_ones_keep_their_margins() {
        let p = Popup { place: Place::Center, ..Popup::default() };
        assert_eq!(p.where_to(&around(), &mut wants(100.0, 50.0)), Rect::new(150.0, 275.0, 100.0, 50.0));
        let p = Popup { place: Place::Point, x: 390.0, y: 2.0, ..Popup::default() };
        assert_eq!(p.where_to(&around(), &mut wants(100.0, 50.0)), Rect::new(292.0, 8.0, 100.0, 50.0));
    }

    #[test]
    fn a_submenu_flips_when_only_the_other_side_has_room() {
        let p = Popup { place: Place::Side, ..anchored() };
        let mut a = around();
        assert_eq!(p.where_to(&a, &mut wants(100.0, 50.0)).x, 100.0);
        a.beside.x = 300.0;
        assert_eq!(p.where_to(&a, &mut wants(100.0, 50.0)).x, 200.0);
    }

    #[test]
    fn the_transitions_turn_back_from_what_is_drawn() {
        let mut p = Popup { enter_ms: 100.0, exit_ms: 100.0, content: Some(item()), ..Popup::default() };
        assert!(p.begin_open() && !p.begin_open());
        assert!(p.step_motion(1.0));
        assert!(p.step_motion(1.05));
        let drawn = p.motion_alpha();
        p.frame.w = 10.0;
        assert!(p.begin_close(false) && p.going);
        assert!((p.motion_alpha() - drawn).abs() < 1.0e-5);
        assert!(p.begin_open());
        assert!((p.motion_alpha() - drawn).abs() < 1.0e-5);
        assert!(!p.step_motion(2.0));
        assert_eq!(p.motion_alpha(), 1.0);
    }

    #[test]
    fn back_closes_the_topmost_and_a_modal_one_keeps_the_key() {
        let mut cx = Cx::manual();
        let (a, b) = (create(&mut cx), create(&mut cx));
        open(&mut cx, b);
        open(&mut cx, a);
        let mut d = |_: &mut Cx, _: Fire, _: &mut Args| {};
        assert!(close_top(&mut cx, &mut d));
        assert!(!get(&cx, a).expect("made").opened() && get(&cx, b).expect("made").opened());
        let p = get_mut(&mut cx, b).expect("made");
        (p.close_on_escape, p.modal) = (false, true);
        assert!(close_top(&mut cx, &mut d) && any_open(&cx));
        assert!(overlay::blocks(&cx, Vec2::new(1.0, 1.0)));
        close(&mut cx, &mut d, b);
        assert!(!close_top(&mut cx, &mut d) && !any_open(&cx));
    }

    #[test]
    fn back_passes_by_another_windows_popup_and_a_window_of_its_own() {
        let mut cx = Cx::manual();
        let mut d = |_: &mut Cx, _: Fire, _: &mut Args| {};
        // a Window's layer, claimed for its window, as modal as a phone shows one
        let window = create(&mut cx);
        open(&mut cx, window);
        let p = get_mut(&mut cx, window).expect("made");
        (p.close_on_escape, p.modal) = (false, true);
        claim(&mut cx, window, SessionId(7));
        // neither from the app's window nor from its own
        assert!(!close_top(&mut cx, &mut d));
        cx.tree.use_session(SessionId(7));
        assert!(!close_top(&mut cx, &mut d));
        assert!(get(&cx, window).expect("made").opened());
    }

    #[test]
    fn a_windows_shortcut_hears_its_keys() {
        // A Window of its own: its frames route input under an empty item of the host's,
        // and its Shortcuts are what its layer holds (an app's Ctrl+L did nothing, 12-18).
        use crate::focus::{KeyInput, Shortcut};
        let mut cx = Cx::manual();
        let fired = std::rc::Rc::new(std::cell::Cell::new(0));
        let f = fired.clone();
        let mut d = move |_: &mut Cx, fr: Fire, _: &mut Args| f.set(f.get() + fr.index as i32);
        let content = cx.tree.create(crate::item::Kind::Item(Default::default()));
        let mut s = Shortcut::default();
        s.on_activated = Some(Fire { owner: 0, index: 1 });
        s.set_sequence_text("Ctrl+L");
        let sc = cx.tree.create_shortcut(s);
        cx.tree.add(content, sc);
        let window = create(&mut cx);
        get_mut(&mut cx, window).expect("made").content = Some(content);
        open(&mut cx, window);
        claim(&mut cx, window, SessionId(7));
        let host_root = cx.tree.create(crate::item::Kind::Item(Default::default()));
        let ctrl_l = KeyInput { press: true, key: b'L' as i32, modifiers: crate::keys::ControlModifier, text: String::new(), auto_repeat: false, serial: 1 };
        // in the app's own window it is not this Window's
        let c = Ctx::default();
        crate::focus::deliver(&mut cx, &mut d, &c, host_root, &ctrl_l);
        assert_eq!(fired.get(), 0);
        // in the Window's frames it is
        cx.tree.use_session(SessionId(7));
        let c = Ctx { session: SessionId(7), ..Ctx::default() };
        crate::focus::deliver(&mut cx, &mut d, &c, host_root, &KeyInput { serial: 2, ..ctrl_l });
        assert_eq!(fired.get(), 1);
    }

    #[test]
    fn a_scrim_takes_the_opacity() {
        assert_eq!(scrim_color(Color::new(0x8000_0000), 0.5, true), Color::new(0x4000_0000));
        assert_eq!(scrim_color(Color::new(0x8000_0000), 0.5, false), Color::new(0));
    }
}
