//! Popups in windows of their own (DIL's WlChild popup half, 2026-10-27): an xdg_popup of
//! the window they were opened from, with no grab -- keys stay with that window, as on
//! Windows and the Mac -- placed by a positioner the compositor slides back onto the
//! screen. See-through round their content, where their shadow is drawn.

use super::Wayland;
use crate::display::{Event, PopupSpec, WinId};
use rdil_sys::linux::wayland::*;

/// What a popup's surface has besides a window's.
#[derive(Default)]
pub(super) struct PopupRole {
    pub(super) xdg_popup: Id,
    pub(super) spec: PopupSpec,
    /// the popup this one is a child of; None: of the window
    below: Option<WinId>,
    /// ...and where that one was when this was placed
    below_at: (f32, f32),
    reposition_token: u32,
}

impl Wayland {
    /// Whether popups can have windows of their own (DIL's WaylandDisplay::popups()).
    pub(super) fn can_make_popups(&self) -> bool {
        if crate::display::inline_popups() || self.g.wm_base.is_none() {
            return false;
        }
        // Over a libdecor frame, its xdg_surface is needed; an old libdecor does not say it.
        self.surf_ref(WinId::MAIN).is_some_and(|s| s.frame.as_ref().is_none_or(|f| f.xdg_surface().is_some()))
    }

    /// The xdg_surface of a window of ours.
    fn xdg_surface_of(&self, owner: WinId) -> Id {
        let Some(s) = self.surf_ref(owner) else { return Id::NONE };
        match &s.frame {
            Some(f) => f.xdg_surface(),
            None => s.xdg_surface,
        }
    }

    fn role(&self, id: WinId) -> Option<&PopupRole> {
        self.surf_ref(id)?.popup.as_ref()
    }

    fn role_mut(&mut self, id: WinId) -> Option<&mut PopupRole> {
        self.surf(id)?.popup.as_mut()
    }

    /// xdg-shell's popups are a stack: a new one is a child of the topmost one, and they go
    /// from the top down. Made a child of the window while a menu was up, a submenu had the
    /// compositor (GNOME) dismiss both. The one a new popup goes on: the topmost of the same
    /// window's. A tooltip is never one: it is taken down instead.
    fn popup_below(&self, id: WinId) -> Option<WinId> {
        let owner = self.role(id)?.spec.owner;
        self.popup_stack.iter().rev().copied().find(|&p| p != id && self.role(p).is_some_and(|r| !r.spec.passive && r.spec.owner == owner))
    }

    /// Off the stack, whatever is on top of it first (a parent menu closes before its
    /// submenu does): those still open are made again by their next place().
    pub(super) fn unstack_popup(&mut self, id: WinId) {
        while self.popup_stack.contains(&id) && self.popup_stack.last() != Some(&id) {
            let Some(&top) = self.popup_stack.last() else { break };
            self.drop_popup_role(top);
        }
        self.popup_stack.retain(|&p| p != id);
        if let Some(r) = self.role_mut(id) {
            r.below = None;
        }
    }

    /// Where it goes, in the parent's window geometry (logical px): its top-left as a
    /// point, with its own size; what would leave the screen slides back onto it. The
    /// parent is the window or the popup below (frames are both in the window's pixels);
    /// the anchor stays inside the parent, as the protocol asks, and the rest of the way is
    /// the offset -- a submenu flipped to the left of its menu starts outside it.
    fn positioner(&mut self, id: WinId, spec: &PopupSpec) -> Id {
        let Some(s) = self.surf_ref(id) else { return Id::NONE };
        let k = 120.0 / s.scale120.max(1) as f32;
        let below = s.popup.as_ref().and_then(|r| r.below);
        let (bx, by, bw, bh) = below.and_then(|b| self.surf_ref(b)).and_then(|b| b.popup.as_ref().map(|r| (r.spec.frame.x, r.spec.frame.y, b.win.logical_w, b.win.logical_h))).unwrap_or((0.0, 0.0, 0, 0));
        let mut lx = ((spec.frame.x - bx) * k).round() as i32;
        let mut ly = ((spec.frame.y - by) * k).round() as i32;
        // A window libdecor frames: its window geometry is the frame's, title bar and all,
        // and the positioner's place is in it -- the content's point moved by where the
        // content is in the frame. Left out, every popup opened from it went up by the title
        // bar's height: a Tools menu over its button instead of below it (2026-12-20, GNOME).
        if below.is_none()
            && let (Some(d), Some(f)) = (self.decor.as_ref(), self.surf_ref(spec.owner).and_then(|o| o.frame.as_ref()))
        {
            (lx, ly) = d.translate(f, lx, ly);
        }
        let ax = if below.is_some() { lx.min(bw - 1).max(0) } else { lx };
        let ay = if below.is_some() { ly.min(bh - 1).max(0) } else { ly };
        let lw = ((spec.frame.w * k).round() as i32).max(1);
        let lh = ((spec.frame.h * k).round() as i32).max(1);
        let c = &self.conn;
        let pos = c.create(self.g.wm_base, xdg_wm_base::req::CREATE_POSITIONER, &[Arg::NewId], &XDG_POSITIONER, c.version(self.g.wm_base));
        c.request(pos, xdg_positioner::req::SET_SIZE, &[Arg::Int(lw), Arg::Int(lh)]);
        c.request(pos, xdg_positioner::req::SET_ANCHOR_RECT, &[Arg::Int(ax), Arg::Int(ay), Arg::Int(1), Arg::Int(1)]);
        if (ax, ay) != (lx, ly) {
            c.request(pos, xdg_positioner::req::SET_OFFSET, &[Arg::Int(lx - ax), Arg::Int(ly - ay)]);
        }
        c.request(pos, xdg_positioner::req::SET_ANCHOR, &[Arg::Uint(xdg_positioner::anchor::TOP_LEFT)]);
        c.request(pos, xdg_positioner::req::SET_GRAVITY, &[Arg::Uint(xdg_positioner::gravity::BOTTOM_RIGHT)]);
        c.request(pos, xdg_positioner::req::SET_CONSTRAINT_ADJUSTMENT, &[Arg::Uint(xdg_positioner::constraint_adjustment::SLIDE_X | xdg_positioner::constraint_adjustment::SLIDE_Y)]);
        if let Some(s) = self.surf(id) {
            s.win.logical_w = lw;
            s.win.logical_h = lh;
            if let Some(r) = s.popup.as_mut() {
                r.below_at = (bx, by);
            }
        }
        pos
    }

    fn make_popup_role(&mut self, id: WinId, spec: &PopupSpec) -> bool {
        // A menu or a dialog goes under no tooltip: what tooltips are up come down, and are
        // made again on top.
        if !spec.passive {
            let mut i = self.popup_stack.len();
            while i > 0 {
                i -= 1;
                if let Some(&p) = self.popup_stack.get(i)
                    && self.role(p).is_some_and(|r| r.spec.passive)
                {
                    self.drop_popup_role(p);
                }
            }
        }
        let below = self.popup_below(id);
        if let Some(r) = self.role_mut(id) {
            r.below = below;
        }
        let parent = match below {
            Some(b) => self.surf_ref(b).map_or(Id::NONE, |s| s.xdg_surface),
            None => self.xdg_surface_of(spec.owner),
        };
        if parent.is_none() {
            return false;
        }
        self.popup_stack.push(id);
        let version = self.conn.version(self.g.wm_base);
        let Some(surface) = self.surf_ref(id).map(|s| s.surface) else { return false };
        let xs = self.conn.create(self.g.wm_base, xdg_wm_base::req::GET_XDG_SURFACE, &[Arg::NewId, Arg::Object(surface)], &XDG_SURFACE, version);
        if let Some(s) = self.surf(id) {
            s.configured = false;
            s.win.configured = false;
            s.xdg_surface = xs;
        }
        let pos = self.positioner(id, spec);
        let xp = self.conn.create(xs, xdg_surface::req::GET_POPUP, &[Arg::NewId, Arg::Object(parent), Arg::Object(pos)], &XDG_POPUP, version);
        self.conn.destroy(pos, Some(xdg_positioner::req::DESTROY));
        if let Some(r) = self.role_mut(id) {
            r.xdg_popup = xp;
        }
        self.conn.request(surface, wl_surface::req::COMMIT, &[]);
        for _ in 0..50 {
            if self.surf_ref(id).is_none_or(|s| s.configured) || self.dead {
                break;
            }
            self.roundtrip();
        }
        self.surf_ref(id).is_some_and(|s| s.configured)
    }

    fn drop_popup_role(&mut self, id: WinId) {
        self.unstack_popup(id);
        let c = &self.conn;
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::as_mut) else { return };
        // A new xdg_surface may not be made for a surface with a buffer on it (xdg_wm_base:
        // a client error): unmapped first. Its frame callback may then never come --
        // dropped with it, or no frame would be drawn again.
        c.request(s.surface, wl_surface::req::ATTACH, &[Arg::Object(Id::NONE), Arg::Int(0), Arg::Int(0)]);
        c.request(s.surface, wl_surface::req::COMMIT, &[]);
        c.destroy(s.frame_cb, None);
        s.frame_cb = Id::NONE;
        s.frame_pending = false;
        s.deferred = false;
        s.early = false;
        if let Some(r) = s.popup.as_mut() {
            c.destroy(r.xdg_popup, Some(xdg_popup::req::DESTROY));
            r.xdg_popup = Id::NONE;
        }
        c.destroy(s.xdg_surface, Some(xdg_surface::req::DESTROY));
        s.xdg_surface = Id::NONE;
        s.win.wants_frame = true;
    }

    /// A popup's window (DIL's create_popup()): drawn at the scale of the window it was
    /// opened from, its frame being in that window's pixels.
    pub(super) fn make_popup(&mut self, spec: &PopupSpec) -> Option<WinId> {
        if !self.surf_ref(WinId::MAIN).is_some_and(|s| s.configured) {
            return None;
        }
        let scale120 = self.surf_ref(spec.owner).map_or(120, |s| s.scale120);
        let id = WinId(self.surfs.iter().position(Option::is_none).unwrap_or(self.surfs.len()) as u32);
        let c = &self.conn;
        let surface = c.create(self.g.compositor, wl_compositor::req::CREATE_SURFACE, &[Arg::NewId], &WL_SURFACE, c.version(self.g.compositor));
        let mut s = super::Surf { surface, scale120, popup: Some(PopupRole { spec: *spec, ..PopupRole::default() }), ..super::Surf::default() };
        s.win.scale = scale120 as f32 / 120.0;
        s.win.active = false;
        if self.g.fractional.is_some() && self.g.viewporter.is_some() {
            s.viewport = c.create(self.g.viewporter, wp_viewporter::req::GET_VIEWPORT, &[Arg::NewId, Arg::Object(surface)], &WP_VIEWPORT, 1);
        }
        // a tooltip lets every press through to what is under it
        if spec.passive {
            let none = c.create(self.g.compositor, wl_compositor::req::CREATE_REGION, &[Arg::NewId], &WL_REGION, 1);
            c.request(surface, wl_surface::req::SET_INPUT_REGION, &[Arg::Object(none)]);
            c.destroy(none, Some(wl_region::req::DESTROY));
        }
        if id.0 as usize == self.surfs.len() {
            self.surfs.push(Some(s));
        } else {
            self.surfs[id.0 as usize] = Some(s);
        }
        if !self.make_popup_role(id, spec) {
            rdil_core::log::error("rdil", "the compositor never configured a popup's window");
            self.destroy_surface(id);
            return None;
        }
        let (lw, lh) = self.surf_ref(id).map_or((1, 1), |s| (s.win.logical_w, s.win.logical_h));
        self.apply_size(id, lw, lh);
        if !self.make_egl_window(id) {
            self.destroy_surface(id);
            return None;
        }
        if std::env::var_os("DIL_LOG_WINDOWS").is_some()
            && let Some(s) = self.surf_ref(id)
        {
            rdil_core::log::info("rdil", &format!("popup surface {}x{} px at {},{} of its parent", s.win.fb_w, s.win.fb_h, spec.frame.x.round(), spec.frame.y.round()));
        }
        Some(id)
    }

    /// Moved to where its popup now is (DIL's WlChild::place): repositioned where the shell
    /// can (xdg_wm_base 3), else made again on the same surface.
    pub(super) fn place(&mut self, id: WinId, spec: &PopupSpec) {
        let Some(r) = self.role(id) else { return };
        let (was, xp, below, below_at) = (r.spec, r.xdg_popup, r.below, r.below_at);
        if let Some(r) = self.role_mut(id) {
            r.spec = *spec;
        }
        let below_moved = below.and_then(|b| self.role(b)).is_some_and(|b| (b.spec.frame.x, b.spec.frame.y) != below_at);
        if xp.is_some() && was.frame == spec.frame && was.owner == spec.owner && !below_moved {
            return;
        }
        if self.conn.version(self.g.wm_base) >= 3 && was.owner == spec.owner && xp.is_some() {
            let pos = self.positioner(id, spec);
            let token = self.role_mut(id).map_or(0, |r| {
                r.reposition_token += 1;
                r.reposition_token
            });
            self.conn.request(xp, xdg_popup::req::REPOSITION, &[Arg::Object(pos), Arg::Uint(token)]);
            self.conn.destroy(pos, Some(xdg_positioner::req::DESTROY));
        } else {
            // an older shell: the popup made again on the same surface
            self.drop_popup_role(id);
            if !self.make_popup_role(id, spec) {
                return;
            }
            if let Some(s) = self.surf(id) {
                s.win.remapped = true;
            }
        }
        let (lw, lh) = self.surf_ref(id).map_or((1, 1), |s| (s.win.logical_w, s.win.logical_h));
        self.apply_size(id, lw, lh);
    }

    pub(super) fn popup_configure(&mut self, id: WinId, serial: u32) {
        let conn = &self.conn;
        let Some(s) = self.surfs.get_mut(id.0 as usize).and_then(Option::as_mut) else { return };
        conn.request(s.xdg_surface, xdg_surface::req::ACK_CONFIGURE, &[Arg::Uint(serial)]);
        s.configured = true;
        s.win.configured = true;
        s.win.wants_frame = true;
    }

    /// The compositor took it down (its parent went): what is open in windows of their own
    /// closes.
    pub(super) fn on_popup_done(&mut self, id: WinId) {
        if let Some(s) = self.surf(id) {
            s.configured = false;
            s.win.configured = false;
        }
        self.events.push(Event::DismissPopups);
    }

    /// Where the window is on its output is the compositor's secret: what a popup may cover
    /// is any place the output could be, the window's own size from each of its edges; the
    /// positioner slides back what leaves it. `at` is not heard: no global coordinates to
    /// tell one output from another by.
    pub(super) fn popup_work_area(&mut self, owner: WinId, _at: Option<rdil_ui::Rect>) -> Option<rdil_ui::Rect> {
        let s = self.surf_ref(owner)?;
        let (fw, fh) = (s.win.fb_w, s.win.fb_h);
        if fw <= 0 || fh <= 0 {
            return None;
        }
        let on = s.entered.first().and_then(|e| self.outputs.iter().position(|o| o.id == *e)).unwrap_or(0);
        let (mut ow, mut oh) = self.outputs.get(on).map_or((0, 0), |o| (o.mode_w, o.mode_h));
        if ow < fw || oh < fh {
            ow = ow.max(2 * fw);
            oh = oh.max(2 * fh);
        }
        Some(rdil_ui::Rect::new((fw - ow) as f32, (fh - oh) as f32, (2 * ow - fw) as f32, (2 * oh - fh) as f32))
    }
}
