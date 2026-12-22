"""R9: popups in windows of their own and Window layers claimed by a session (DIL's
dil_popup.cpp: PopupHost, Popup::claim / mine / windowed / place_window, and the overlay
passes filtered by Ctx::session). With no host nothing changes. One-off patch, kept as
the record of what changed in crates/rdil-ui/src/popup.rs."""
import pathlib

P = pathlib.Path(__file__).resolve().parents[2] / "crates/rdil-ui/src/popup.rs"
s = P.read_text(encoding="utf-8")


def sub(old, new):
    global s
    assert old in s, old[:80]
    s = s.replace(old, new, 1)


sub("""/// What the [`Cx`] holds for this module.
#[derive(Debug, Default)]
pub(crate) struct Popups {""", """/// A desktop host that shows a popup -- a Menu, a ComboBox's list, a ToolTip, a Dialog --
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
pub(crate) struct Popups {""")

sub("""    /// the popup each control keeps, by the control's root item ([`popup_for`])
    owned: Vec<(ItemId, PopupId)>,
}""", """    /// the popup each control keeps, by the control's root item ([`popup_for`])
    owned: Vec<(ItemId, PopupId)>,
    /// the host that gives popups windows of their own (R9)
    host: Option<Box<dyn PopupHost>>,
}

impl std::fmt::Debug for Popups {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Popups").field("stack", &self.stack).field("host", &self.host.is_some()).finish()
    }
}""")

sub("""/// A new popup of the context's, shut.
pub fn create(cx: &mut Cx) -> PopupId {""", """/// The host that shows popups in windows of their own (DIL's set_popup_host).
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
    let p = cx.popups.all.iter().map(|p| &p.1).find(|p| p.open && p.content == Some(top))?;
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

/// A new popup of the context's, shut.
pub fn create(cx: &mut Cx) -> PopupId {""")

sub("""/// Its control is going away.
pub fn destroy(cx: &mut Cx, id: PopupId) {
    cx.popups.hide(id);""", """/// Its control is going away.
pub fn destroy(cx: &mut Cx, id: PopupId) {
    host_close(cx, id);
    cx.popups.hide(id);""")

sub("""pub fn close(cx: &mut Cx, d: Dispatch<'_>, id: PopupId) {
    let Some(p) = cx.popups.get_mut(id) else { return };
    if !p.begin_close() {
        return;
    }
    let (going, content) = (p.going, p.content);
    if !going {
        cx.popups.hide(id);
    }""", """pub fn close(cx: &mut Cx, d: Dispatch<'_>, id: PopupId) {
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
    host_close(cx, id);""")

# ---- the overlay ----

sub("""    /// A component's own layout, done: every popup places what it shows.
    pub fn layout(cx: &mut Cx, c: &Ctx, d: Dispatch<'_>) {
        for id in cx.popups.stack.clone() {
            let Some(p) = cx.popups.get(id).filter(|p| p.open) else { continue };
            let Some(content) = p.content else { continue };
            let screen = p.screen;
            take_language_mirror(cx, content);""", """    /// How far anything under `it` paints past `box`, px (DIL's past_box).
    fn past_box(cx: &Cx, it: ItemId, b: Rect, scale: f32, depth: i32) -> f32 {
        let Some(n) = cx.tree.get(it) else { return 0.0 };
        if !n.visible || depth > 6 {
            return 0.0;
        }
        let mut most = 0.0f32;
        // what it paints past its frame itself (a glow, a shadow), or a layer does
        let own = match cx.tree.effect_item(it) {
            Some(crate::layer::EffectItem::Glow(g)) => g.paint_outset(n.frame, n.visible),
            Some(crate::layer::EffectItem::Shadow(s)) if n.visible && s.color.opaque() => {
                (if s.blur < 0.0 { 30.0 } else { s.blur }) + s.spread.max(0.0) + s.offset_x.abs().max(s.offset_y.abs()) + 1.0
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
        Around { scale: if c.scale > 0.0 { c.scale } else { 1.0 }, bounds, anchor, beside, rtl: rdil_text::i18n::is_rtl(&rdil_text::i18n::current_language()) }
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

    /// A component's own layout, done: every popup places what it shows.
    pub fn layout(cx: &mut Cx, c: &Ctx, d: Dispatch<'_>) {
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
            }""")

sub("""        if p.going {
            // closed, fading out where it was: drawn, and nothing else
            let Some(p) = cx.popups.get_mut(id) else { return };""", """        if p.going {
            if !mine(cx, id, c.session) {
                return;
            }
            // closed, fading out where it was: drawn, and nothing else
            let Some(p) = cx.popups.get_mut(id) else { return };""")

sub("""        if !p.open {
            return;
        }
        let before = p.frame;
        if let Some(p) = cx.popups.get_mut(id) {
            p.screen = c.bounds;
        }""", """        if !p.open {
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
        let before = p.frame;
        if let Some(p) = cx.popups.get_mut(id) {
            p.screen = c.bounds;
        }""")

sub("""    /// Whether `p` is on this popup, whether or not anything of it listens there. Not a
    /// layer that fills the screen: a Drawer's is up all the time to hear its edge.
    fn covered(p: &Popup, at: Vec2) -> bool {
        p.open && p.content.is_some() && !p.passive && p.place != Place::Fill && p.frame.contains(at)
    }

    /// Whether it keeps a press at `at` from what is under it.
    fn blocking(p: &Popup, at: Vec2) -> bool {
        (p.open && p.modal) || covered(p, at)
    }

    /// The handlers under `at`, topmost popup first, appended to `out`. Says the place in
    /// the stack of the topmost popup that gave one.
    pub fn hit(cx: &Cx, at: Vec2, out: &mut Vec<HandlerId>) -> Option<usize> {
        let mut top = None;
        for (i, &id) in cx.popups.stack.iter().enumerate().rev() {
            let Some(p) = cx.popups.get(id) else { continue };
            let had = out.len();
            if p.open
                && !p.passive
                && p.frame.contains(at)
                && let Some(content) = p.content
            {
                cx.tree.hit_at(content, at, out);
            }
            if out.len() > had && top.is_none() {
                top = Some(i);
            }
            // what a popup keeps from the tree it keeps from those under it too
            if blocking(p, at) {
                break;
            }
        }
        top
    }

    /// Whether any popup keeps the press from the tree beneath.
    pub fn blocks(cx: &Cx, at: Vec2) -> bool {
        cx.popups.stack.iter().filter_map(|&id| cx.popups.get(id)).any(|p| blocking(p, at))
    }""", """    /// Whether `p` is on this popup, whether or not anything of it listens there. Not a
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
    }""")

sub("""    /// One popup told of a press it did not take; true when the press is spent on the
    /// closing.
    fn told(cx: &mut Cx, at: Vec2, id: PopupId, d: Dispatch<'_>) -> bool {
        let Some(p) = cx.popups.get(id) else { return false };
        if !p.open || !p.dismiss_on_press {
            return false;
        }
        // a cascading submenu pressed on the row it hangs from stays up
        if p.cascaded && anchor_at(cx, p, at) {
            return false;
        }
        // inside it, on nothing that listens, is not elsewhere
        if p.frame.contains(at) {
            return false;
        }""", """    /// Whether `content` opened `p`, or a popup that did, and so on up: a combo box's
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
        let Some(p) = cx.popups.get(id) else { return false };""")

sub("""    pub fn pressed_elsewhere(cx: &mut Cx, at: Vec2, d: Dispatch<'_>) -> bool {
        // a press on a popup's own surface is not outside those under it
        let from = cx.popups.stack.iter().rposition(|&id| cx.popups.get(id).is_some_and(|p| covered(p, at))).map_or(0, |i| i + 1);""", """    pub fn pressed_elsewhere(cx: &mut Cx, at: Vec2, d: Dispatch<'_>) -> bool {
        // a press on a popup's own surface is not outside those under it
        let from = cx.popups.stack.iter().rposition(|&id| cx.popups.get(id).is_some_and(|p| covered(cx, p, at))).map_or(0, |i| i + 1);""")

sub("""    pub fn key_root(cx: &Cx) -> Option<ItemId> {
        cx.popups.stack.iter().rev().filter_map(|&id| cx.popups.get(id)).filter(|p| p.open && p.takes_keys).find_map(|p| p.content.filter(|&c| cx.tree.active_focus_item(c).is_some()))
    }""", """    pub fn key_root(cx: &Cx) -> Option<ItemId> {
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
    }""")

s = s.replace("        assert!(p.begin_close() && p.going);", "        assert!(p.begin_close(false) && p.going);")
P.write_text(s, encoding="utf-8")
print("ok")
