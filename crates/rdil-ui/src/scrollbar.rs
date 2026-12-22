//! ScrollBar and ScrollIndicator (dil_scrollbar.cpp): ScrollBar, attached to a
//! Flickable or a ScrollView as `ScrollBar.vertical: ScrollBar { }`. It sits along the
//! viewport's right or bottom edge, over the content, shows where the viewport is, and can
//! be dragged. With the AsNeeded policy it shows while the content moves or the bar is
//! held, then fades.
//!
//! In rdil a bar is an item kind of its own (`Kind::ScrollBar`), its state in the tree's
//! side arena. An attached bar is not one of its Flickable's children, but is inside it:
//! the Flickable arranges, ticks and paints it.

use crate::Cx;
use crate::input::{Dispatch, Handler, HandlerId, HandlerKind, Hook, What, grab_exclusive};
use crate::item::{ItemId, Kind, Tree};
use crate::paint::paint_mix;
use crate::values::{Color, Constraints, Ctx, Rect, Size, SizeMode, Vec2, fit};
use rdil_core::Idx;
use rdil_render::draw::{Corners, DrawList, Flush};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarId(pub(crate) Idx<ScrollBar>);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarPolicy {
    #[default]
    AsNeeded,
    AlwaysOff,
    AlwaysOn,
}

#[derive(Clone, Debug)]
pub struct ScrollBar {
    pub policy: BarPolicy,
    pub interactive: bool,
    /// the handle
    pub color: Color,
    /// the handle while held
    pub pressed_color: Color,
    /// behind it; none by default
    pub track_color: Color,
    /// the handle's least length, as a share of the track
    pub minimum_size: f32,
    /// px between the bar and the viewport's edges; < 0: 2 dp
    pub padding: f32,
    // With AsNeeded: how long the bar stays once the content stops, then how long it takes
    // to fade, in ms.
    pub linger_ms: f32,
    pub fade_ms: f32,
    /// px between the bar's edges and a contentItem drawn as its handle
    pub part_padding: f32,
    /// The background and contentItem: drawn over the track and the handle, at the
    /// bar's fade, instead of its own colours.
    pub background_item: Option<ItemId>,
    pub content_item: Option<ItemId>,
    /// The writable `active`, or'ed with what the bar knows
    pub active_override: bool,
    pub hover_enabled: bool,
    /// Dil.Vertical (2) or Dil.Horizontal (1)
    pub orientation: i32,
    /// dp, when no width (or height) was given: 6, a ScrollIndicator's 4
    pub default_thickness: f32,
    flick: Option<ItemId>,
    vertical: bool,
    /// how visible it is now, 0..1
    alpha: f32,
    /// seconds since it was last active
    idle: f32,
    /// the frame time it was last active; < 0: not ticked yet
    active_at: f64,
    /// padding in px, resolved in arrange
    pad: f32,
    /// the flickable's wheel serial when last looked at
    wheel_seen: u32,
    standalone: bool,
    hovered: bool,
}

impl Default for ScrollBar {
    fn default() -> ScrollBar {
        ScrollBar {
            policy: BarPolicy::AsNeeded,
            interactive: true,
            color: Color::rgba(255, 255, 255, 110),
            pressed_color: Color::rgba(255, 255, 255, 200),
            track_color: Color::default(),
            minimum_size: 0.1,
            padding: -1.0,
            linger_ms: 450.0,
            fade_ms: 200.0,
            part_padding: 0.0,
            background_item: None,
            content_item: None,
            active_override: false,
            hover_enabled: false,
            orientation: 2,
            default_thickness: 6.0,
            flick: None,
            vertical: true,
            alpha: 0.0,
            idle: 0.0,
            active_at: -1.0,
            pad: 0.0,
            wheel_seen: 0,
            standalone: false,
            hovered: false,
        }
    }
}

impl ScrollBar {
    /// A ScrollBar that only shows: thinner, and nothing can take hold of it.
    pub fn indicator() -> ScrollBar {
        ScrollBar { interactive: false, default_thickness: 4.0, ..ScrollBar::default() }
    }
    pub fn vertical(&self) -> bool {
        self.vertical
    }
    /// a mouse over it, with hoverEnabled
    pub fn hovered(&self) -> bool {
        self.hovered
    }
    /// how visible it is now (its fade), 0..1
    pub fn shown(&self) -> f32 {
        self.alpha
    }
    pub fn standalone(&self) -> bool {
        self.standalone
    }
}

/// Taking hold of a bar.
#[derive(Clone, Debug)]
pub struct BarGrab {
    point: i32,
    /// where on the handle it was taken, px
    grip: f32,
}

impl Default for BarGrab {
    fn default() -> BarGrab {
        BarGrab { point: -1, grip: 0.0 }
    }
}

impl BarGrab {
    pub(crate) fn approves_takeover(&self) -> bool {
        self.point < 0
    }
}

fn faded(col: Color, alpha: f32) -> Color {
    let a = (((col.v >> 24) & 0xFF) as f32 * alpha + 0.5) as u32;
    Color::new((col.v & 0x00FF_FFFF) | (a << 24))
}

impl Tree {
    /// A ScrollBar, not yet on anything.
    pub fn create_scroll_bar(&mut self, bar: ScrollBar) -> ItemId {
        let payload = BarId(self.bars.insert(bar));
        let id = self.create(Kind::ScrollBar(payload));
        if let Some(n) = self.get_mut(id) {
            n.w_mode = SizeMode::Content;
            n.h_mode = SizeMode::Content;
        }
        let mut h = Handler::tap(crate::tap::TapHandler::default());
        // hovered, when hoverEnabled
        crate::input::making::<BarGrab>();
        (h.kind, h.item_like, h.wants_hover, h.what) = (HandlerKind::Drag, true, true, What::BarGrab(BarGrab::default()));
        self.attach_handler(id, h);
        // its fade runs on the clock, with nothing written: watched, by what it draws from
        self.watch_paint(id);
        id
    }

    fn bar_id(&self, id: ItemId) -> Option<BarId> {
        match self.get(id)?.kind {
            Kind::ScrollBar(b) => Some(b),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn scroll_bar(&self, id: ItemId) -> Option<&ScrollBar> {
        if <ScrollBar as rdil_core::used::Optional>::used().on() { self.scroll_bar_made(id) } else { None }
    }

    fn scroll_bar_made(&self, id: ItemId) -> Option<&ScrollBar> {
        self.bars.get(self.bar_id(id)?.0)
    }

    #[inline(always)]
    pub fn scroll_bar_mut(&mut self, id: ItemId) -> Option<&mut ScrollBar> {
        if <ScrollBar as rdil_core::used::Optional>::used().on() { self.scroll_bar_mut_made(id) } else { None }
    }

    fn scroll_bar_mut_made(&mut self, id: ItemId) -> Option<&mut ScrollBar> {
        let b = self.bar_id(id)?;
        self.bars.get_mut(b.0)
    }

    fn bar_grab(&self, id: ItemId) -> Option<&BarGrab> {
        self.get(id)?.handlers.iter().find_map(|&h| match &self.handler(h)?.what {
            What::BarGrab(g) => Some(g),
            _ => None,
        })
    }

    pub fn bar_pressed(&self, id: ItemId) -> bool {
        self.bar_grab(id).is_some_and(|g| g.point >= 0)
    }

    /// Puts the bar on `flick`'s right edge, or its bottom one.
    pub fn bar_attach_to(&mut self, bar: ItemId, flick: ItemId, vertical: bool) {
        if self.flickable(flick).is_none() {
            return;
        }
        let Some(b) = self.scroll_bar_mut(bar) else { return };
        (b.flick, b.vertical) = (Some(flick), vertical);
        if let Some(f) = self.flickable_mut(flick) {
            if vertical {
                f.bar_v = Some(bar);
            } else {
                f.bar_h = Some(bar);
            }
        }
        // not a child, but inside it: a disabled Flickable disables its bars
        if let Some(n) = self.get_mut(bar) {
            n.parent = Some(flick);
        }
    }

    /// Whether `flick` has a bar along that axis (DIL's Flickable::has_bar).
    pub fn flick_has_bar(&self, flick: ItemId, vertical: bool) -> bool {
        self.flickable(flick).is_some_and(|f| if vertical { f.bar_v.is_some() } else { f.bar_h.is_some() })
    }

    /// The bar leaves the Flickable it is on for `flick`, on the same axis (DIL's
    /// ScrollBar::move_to): a TextArea written in a ScrollView hands its bar to the view.
    pub fn bar_move_to(&mut self, bar: ItemId, flick: ItemId) {
        let Some((was, vertical)) = self.scroll_bar_mut(bar).map(|b| (b.flick, b.vertical)) else { return };
        if was == Some(flick) {
            return;
        }
        if let Some(f) = was.and_then(|w| self.flickable_mut(w)) {
            if vertical {
                f.bar_v = None;
            } else {
                f.bar_h = None;
            }
        }
        if let Some(b) = self.scroll_bar_mut(bar) {
            b.standalone = false;
        }
        self.bar_attach_to(bar, flick, vertical);
    }

    /// Scrolls `flick` from wherever its own container puts it: ScrollBar written as
    /// an element, `ScrollBar.vertical: bar` on the Flickable.
    pub fn bar_attach_standalone(&mut self, bar: ItemId, flick: ItemId, vertical: bool) {
        if self.flickable(flick).is_none() {
            return;
        }
        let Some(b) = self.scroll_bar_mut(bar) else { return };
        (b.flick, b.vertical, b.standalone) = (Some(flick), vertical, true);
        if let Some(f) = self.flickable_mut(flick) {
            if vertical {
                f.bar_v = Some(bar);
            } else {
                f.bar_h = Some(bar);
            }
        }
        // its parent is whatever holds it; the Flickable only drives it
    }

    /// Each lets go of the other as it goes.
    pub(crate) fn bar_forget(&mut self, id: ItemId) {
        let Some(b) = self.bar_id(id) else { return };
        if let Some(flick) = self.bars.remove(b.0).and_then(|x| x.flick)
            && let Some(f) = self.flickable_mut(flick)
        {
            if f.bar_v == Some(id) {
                f.bar_v = None;
            }
            if f.bar_h == Some(id) {
                f.bar_h = None;
            }
        }
    }

    /// The Flickable went: its bars let go of it.
    pub(crate) fn bars_of_gone(&mut self, flick: ItemId, bars: [Option<ItemId>; 2]) {
        for bar in bars.into_iter().flatten() {
            if let Some(b) = self.scroll_bar_mut(bar)
                && b.flick == Some(flick)
            {
                b.flick = None;
            }
            if let Some(n) = self.get_mut(bar)
                && n.parent == Some(flick)
            {
                n.parent = None;
            }
        }
    }

    pub(crate) fn bar_is_standalone(&self, bar: ItemId) -> bool {
        self.scroll_bar(bar).is_some_and(|b| b.standalone)
    }

    /// held, or the content is moving
    pub fn bar_active(&self, id: ItemId) -> bool {
        let Some(b) = self.scroll_bar(id) else { return false };
        if self.bar_pressed(id) || b.active_override {
            return true;
        }
        b.flick.and_then(|f| self.flickable(f)).is_some_and(|f| if b.vertical { f.moving_v() } else { f.moving_h() })
    }

    /// how much of the content shows, 0..1
    pub fn bar_size(&self, id: ItemId) -> f32 {
        let Some(b) = self.scroll_bar(id) else { return 1.0 };
        b.flick.and_then(|f| self.flickable(f)).map_or(1.0, |f| if b.vertical { f.visible_height_ratio() } else { f.visible_width_ratio() })
    }

    /// where the viewport is over it, 0..1
    pub fn bar_position(&self, id: ItemId) -> f32 {
        let Some(b) = self.scroll_bar(id) else { return 0.0 };
        b.flick.and_then(|f| self.flickable(f)).map_or(0.0, |f| if b.vertical { f.visible_y_position() } else { f.visible_x_position() })
    }

    /// Standalone, as thick as its background asks, or as it is given, else its default;
    /// along the axis, nothing of its own.
    pub(crate) fn bar_measure_content(&mut self, id: ItemId, c: &Ctx, _con: Constraints) -> Size {
        let Some(b) = self.scroll_bar(id) else { return Size::default() };
        if !b.standalone {
            return Size::default();
        }
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        let (vertical, background) = (b.vertical, b.background_item);
        let mut thick = b.default_thickness * dp;
        if let Some(bg) = background {
            let s = self.implicit_size(bg, c);
            let t = if vertical { s.w } else { s.h };
            if t > 0.0 {
                thick = t;
            }
        }
        if vertical { Size { w: thick, h: 0.0 } } else { Size { w: 0.0, h: thick } }
    }

    /// Where the handle runs: the whole bar, or inside its padding when a contentItem
    /// is drawn as the handle.
    fn bar_track(&self, id: ItemId) -> Rect {
        let frame = self.frame(id);
        match self.scroll_bar(id) {
            Some(b) if b.content_item.is_some() && b.part_padding > 0.0 => frame.deflate(b.part_padding),
            _ => frame,
        }
    }

    /// As long as the share of the content that shows, never under `minimum_size`, and at
    /// the far end of the track when the view is at the far end of its range.
    pub fn bar_handle_rect(&self, id: ItemId) -> Rect {
        let mut r = self.bar_track(id);
        let Some(b) = self.scroll_bar(id) else { return r };
        if b.flick.and_then(|f| self.flickable(f)).is_none() {
            return r;
        }

        // In shares of the content; bar_position() counts from the left as drawn, and
        // leaves 0..range while the view is dragged past an end.
        let shows = fit(self.bar_size(id), 0.0, 1.0);
        let at = self.bar_position(id);
        let range = 1.0 - shows;
        let least = fit(b.minimum_size, 0.0, 1.0);
        let full = shows.max(least);
        let past = if at < 0.0 { -at } else { (at - range).max(0.0) };
        let long = (full - past).max(least);

        let from = if at > range {
            1.0 - long
        } else if at > 0.0 && range > 0.0 {
            at / range * (1.0 - long)
        } else {
            0.0
        }; // share of the track

        if b.vertical {
            r.y += from * r.h;
            r.h *= long;
        } else {
            r.x += from * r.w;
            r.w *= long;
        }
        r
    }

    fn bar_scroll_to_handle(&mut self, id: ItemId, start: f32) {
        let Some(b) = self.scroll_bar(id) else { return };
        let Some(flick) = b.flick else { return };
        let v = b.vertical;
        let (tr, hr) = (self.bar_track(id), self.bar_handle_rect(id));
        let len = if v { tr.h } else { tr.w };
        let hl = if v { hr.h } else { hr.w };
        let room = len - hl;
        let from = if v { tr.y } else { tr.x };
        let u = if room > 0.0 { ((start - from) / room).clamp(0.0, 1.0) } else { 0.0 };
        let Some(f) = self.flickable(flick) else { return };
        if v {
            let to = u * f.max_y();
            self.set_content_y(flick, to);
        } else {
            // measured from the left, as the bar is drawn; right to left the content's
            // start is at the right
            let to = if f.flip_x { (1.0 - u) * f.max_x() } else { u * f.max_x() };
            self.set_scroll_x(flick, to);
        }
    }

    /// The background over the track, and its contentItem over the handle.
    fn bar_arrange_parts(cx: &mut Cx, id: ItemId, c: &Ctx, d: Dispatch<'_>) {
        let Some(b) = cx.tree.scroll_bar(id) else { return };
        let (bg, content) = (b.background_item, b.content_item);
        if let Some(bg) = bg {
            let frame = cx.tree.frame(id);
            Tree::arrange_to(cx, bg, c, frame, &mut *d);
        }
        if let Some(content) = content {
            let hr = cx.tree.bar_handle_rect(id);
            Tree::arrange_to(cx, content, c, hr, &mut *d);
        }
    }

    /// Along the viewport's right edge, or its bottom one, inside its padding. As thick as
    /// the bar's `width` (or `height`) says, else its default. `placed` is the frame of
    /// the flickable it rides on, or -- standalone -- where its container put it.
    pub(crate) fn bar_arrange(cx: &mut Cx, id: ItemId, c: &Ctx, placed: Rect, d: Dispatch<'_>) {
        let Some(b) = cx.tree.scroll_bar(id).cloned() else { return };
        let dp = if c.scale > 0.0 { c.scale } else { 1.0 };
        let grab = cx.tree.get(id).and_then(|n| n.handlers.first().copied());
        let Some(flick) = b.flick.filter(|&f| cx.tree.flickable(f).is_some()) else {
            if let Some(n) = cx.tree.get_mut(id) {
                n.frame = Rect::default();
            }
            return;
        };
        // a bar is thin and a finger is not
        if let Some(h) = grab.and_then(|h| cx.tree.handler_mut(h)) {
            h.margin = 8.0 * dp;
        }
        // standalone: where its container put it, anchors and all
        if b.standalone {
            if let Some(n) = cx.tree.get_mut(id) {
                n.frame = placed;
            }
            if let Some(x) = cx.tree.scroll_bar_mut(id) {
                x.pad = if b.padding >= 0.0 { b.padding } else { 0.0 };
            }
            Tree::bar_arrange_parts(cx, id, c, &mut *d);
            return;
        }
        let pad = if b.padding >= 0.0 { b.padding } else { 2.0 * dp };
        // As thick as written, else as its parts ask (implicitWidth, from the
        // background's or the handle's), else its default.
        let Some(n) = cx.tree.get(id) else { return };
        let given = if b.vertical { n.w_mode == SizeMode::Affine && n.w_off > 0.0 } else { n.h_mode == SizeMode::Affine && n.h_off > 0.0 };
        let mirrored = n.mirrored();
        let mut thick = if given {
            if b.vertical { n.w_off } else { n.h_off }
        } else {
            b.default_thickness * dp
        };
        if !given && (b.background_item.is_some() || b.content_item.is_some()) {
            let mut asked = 0.0f32;
            if let Some(bg) = b.background_item {
                let s = cx.tree.implicit_size(bg, c);
                asked = if b.vertical { s.w } else { s.h };
            }
            if let Some(ci) = b.content_item {
                let s = cx.tree.implicit_size(ci, c);
                asked = asked.max((if b.vertical { s.w } else { s.h }) + 2.0 * b.part_padding);
            }
            if asked > 0.0 {
                thick = asked;
            }
        }
        let mut vp = cx.tree.flickable(flick).map_or(Rect::default(), |f| f.viewport());
        // A view filled by a control whose scrolling part clips short of the view (a
        // TextArea's text stops inside its pinned box) keeps the bar it was lent within
        // that same span, not along the whole view.
        if cx.tree.child_count(flick) == 1
            && let Some(only) = cx.tree.child_at(flick, 0)
            && cx.tree.get(only).is_some_and(|k| k.fills_view)
        {
            for i in 0..cx.tree.child_count(only) {
                let Some(k) = cx.tree.child_at(only, i).and_then(|k| cx.tree.get(k)) else { continue };
                if k.view_clip && k.has_view_clip_rect {
                    let r = k.view_clip_rect;
                    let (y0, y1) = (vp.y.max(r.y), (vp.y + vp.h).min(r.y + r.h));
                    let (x0, x1) = (vp.x.max(r.x), (vp.x + vp.w).min(r.x + r.w));
                    if y1 > y0 && x1 > x0 {
                        vp = Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
                    }
                    break;
                }
            }
        }
        // right to left, a vertical bar runs down the left edge
        let frame = if b.vertical {
            Rect { x: if mirrored { vp.x + pad } else { vp.x + vp.w - thick - pad }, y: vp.y + pad, w: thick, h: (vp.h - 2.0 * pad).max(0.0) }
        } else {
            Rect { x: vp.x + pad, y: vp.y + vp.h - thick - pad, w: (vp.w - 2.0 * pad).max(0.0), h: thick }
        };
        if let Some(n) = cx.tree.get_mut(id) {
            n.frame = frame;
        }
        if let Some(x) = cx.tree.scroll_bar_mut(id) {
            x.pad = pad;
        }
        Tree::bar_arrange_parts(cx, id, c, &mut *d);
    }

    pub(crate) fn bar_tick(&mut self, id: ItemId, c: &Ctx) {
        let Some(b) = self.scroll_bar(id) else { return };
        let Some(f) = b.flick.and_then(|f| self.flickable(f)) else { return };
        let (linger, fade) = (b.linger_ms * 0.001, b.fade_ms * 0.001);
        let (policy, wheel) = (b.policy, f.wheel_serial);
        let (active, size) = (self.bar_active(id), self.bar_size(id));
        let Some(b) = self.scroll_bar_mut(id) else { return };
        let target = match policy {
            BarPolicy::AlwaysOff => 0.0,
            BarPolicy::AlwaysOn => 1.0,
            BarPolicy::AsNeeded => {
                // a wheel notch is movement too, for the moment it takes
                let wheeled = wheel != b.wheel_seen;
                b.wheel_seen = wheel;
                let act = active || wheeled;
                // Only when there is something to scroll, while it moves or is held, and a
                // moment after -- and a moment after it first shows, so a list that opens
                // with more than fits says so, then lets go. From the frame clock, not by
                // adding up dt. Nothing to scroll yet is not the moment after it first
                // shows: that starts when there is.
                if act || b.active_at < 0.0 || size >= 0.999 {
                    b.active_at = c.time;
                }
                b.idle = (c.time - b.active_at) as f32;
                if size < 0.999 && b.idle < linger { 1.0 } else { 0.0 }
            }
        };
        // in at once; out over `fade`
        b.alpha = if target >= b.alpha { target } else { target.max(if fade > 0.0 { b.alpha - c.dt / fade } else { 0.0 }) };
        let (alpha, idle) = (b.alpha, b.idle);
        // fading, or showing for a moment after the content stopped
        if alpha != target {
            self.want_next_frame();
        } else if policy != BarPolicy::AlwaysOn && alpha > 0.0 && !active && idle < linger {
            self.want_frame_at(c.time + (linger - idle) as f64);
        }
    }

    /// What it draws from -- its fade, where it and its handle are, held or hovered, its
    /// colours and its parts' own stamps -- so a recording holding a bar at rest is kept.
    pub(crate) fn bar_paint_sig(&self, id: ItemId) -> u64 {
        let Some(b) = self.scroll_bar(id) else { return 0 };
        let mut h = paint_mix(0, b.alpha.to_bits() as u64);
        if b.flick.is_none() || b.alpha <= 0.0 {
            return h; // nothing drawn
        }
        let (frame, hr) = (self.frame(id), self.bar_handle_rect(id));
        for f in [frame.x, frame.y, frame.w, frame.h, hr.x, hr.y, hr.w, hr.h] {
            h = paint_mix(h, f.to_bits() as u64);
        }
        h = paint_mix(h, self.bar_pressed(id) as u64 | (b.hovered as u64) << 1);
        h = paint_mix(h, (b.color.v as u64) << 32 | b.pressed_color.v as u64);
        h = paint_mix(h, b.track_color.v as u64);
        for part in [b.background_item, b.content_item].into_iter().flatten() {
            h = paint_mix(h, self.get(part).map_or(0, |n| n.paint_stamp()) as u64);
        }
        h
    }

    pub(crate) fn bar_paint(cx: &mut Cx, id: ItemId, c: &Ctx, dl: &mut DrawList, d: Dispatch<'_>) {
        let Some(b) = cx.tree.scroll_bar(id).cloned() else { return };
        let frame = cx.tree.frame(id);
        if b.flick.is_none() || b.alpha <= 0.0 || frame.w <= 0.0 || frame.h <= 0.0 {
            return;
        }
        // Its own parts, at its fade: the handle moves with the content, so it is placed
        // again for each frame drawn.
        if b.background_item.is_some() || b.content_item.is_some() {
            if let Some(ci) = b.content_item {
                let hr = cx.tree.bar_handle_rect(id);
                Tree::arrange_to(cx, ci, c, hr, &mut *d);
            }
            let fade = b.alpha < 1.0;
            if fade {
                dl.push_opacity(b.alpha);
            }
            for part in [b.background_item, b.content_item].into_iter().flatten() {
                if cx.tree.get(part).is_some_and(|n| n.visible) {
                    Tree::render(cx, part, c, dl, &mut *d);
                }
            }
            if fade {
                dl.pop_opacity();
            }
            return;
        }
        let round = Corners::all(if b.vertical { frame.w } else { frame.h } * 0.5);
        let track = faded(b.track_color, b.alpha);
        if track.opaque() {
            dl.add_rect_filled(frame.tl(), frame.br(), track.u32(), round, Flush::default());
        }
        let hr = cx.tree.bar_handle_rect(id);
        let handle = faded(if cx.tree.bar_pressed(id) { b.pressed_color } else { b.color }, b.alpha);
        if handle.opaque() {
            dl.add_rect_filled(hr.tl(), hr.br(), handle.u32(), round, Flush::default());
        }
    }

    /// Whether a point may take hold of the bar at all (ScrollBar::hit).
    pub(crate) fn bar_hittable(&self, id: ItemId) -> bool {
        let (Some(b), Some(n)) = (self.scroll_bar(id), self.get(id)) else { return false };
        if !b.interactive || !n.visible || !n.enabled || b.policy == BarPolicy::AlwaysOff {
            return false;
        }
        // Only what shows can be taken hold of. A mouse over a bar that asked for hovering
        // reaches it faded too: `active: hovered || pressed` is what shows such a bar.
        b.alpha > 0.01 || b.hover_enabled
    }
}

fn grab(cx: &mut Cx, h: HandlerId) -> Option<&mut BarGrab> {
    match &mut cx.tree.handler_mut(h)?.what {
        What::BarGrab(g) => Some(g),
        _ => None,
    }
}

fn bar_of(cx: &Cx, h: HandlerId) -> Option<ItemId> {
    cx.tree.handler(h).and_then(|hd| hd.parent)
}

/// Where along the bar a screen point is, in the bar's own coordinates.
fn along(cx: &Cx, bar: ItemId, p: Vec2) -> f32 {
    let l = cx.tree.to_local(bar, p);
    if cx.tree.scroll_bar(bar).is_some_and(|b| b.vertical) { l.y } else { l.x }
}

pub(crate) fn hover(cx: &mut Cx, h: HandlerId, inside: bool) {
    let Some(bar) = bar_of(cx, h) else { return };
    let Some(b) = cx.tree.scroll_bar_mut(bar) else { return };
    let on = b.hover_enabled && inside;
    if on != b.hovered {
        b.hovered = on;
        cx.tree.want_next_frame();
    }
}

pub(crate) fn press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    let Some(bar) = bar_of(cx, h) else { return };
    if grab(cx, h).is_none_or(|g| g.point >= 0) {
        return;
    }
    // not one that does not show (hit lets a hovering mouse through to it)
    let Some(b) = cx.tree.scroll_bar(bar).filter(|b| b.flick.is_some() && b.alpha > 0.01) else { return };
    let vertical = b.vertical;
    // Held first: a press on the track that something else keeps moved the content under
    // it and held nothing.
    if !grab_exclusive(cx, d, h, c, pi) {
        return;
    }
    let p = &mut cx.tree.input.points[pi];
    p.accepted = true;
    let (id, pos) = (p.id, p.pos);
    let hr = cx.tree.bar_handle_rect(bar);
    let at = along(cx, bar, pos);
    let (hs, hl) = if vertical { (hr.y, hr.h) } else { (hr.x, hr.w) };
    // On the handle, it is held where it was taken. On the track, the handle jumps under
    // the finger first.
    let on_handle = at >= hs && at <= hs + hl;
    let grip = if on_handle { at - hs } else { hl * 0.5 };
    if let Some(g) = grab(cx, h) {
        (g.point, g.grip) = (id, grip);
    }
    if !on_handle {
        cx.tree.bar_scroll_to_handle(bar, at - grip);
    }
}

pub(crate) fn hook(cx: &mut Cx, h: HandlerId, pi: usize, hook: Hook) {
    let p = cx.tree.input.points[pi];
    let Some(g) = grab(cx, h) else { return };
    if p.id != g.point {
        return;
    }
    match hook {
        Hook::Move => {
            let grip = g.grip;
            let Some(bar) = bar_of(cx, h) else { return };
            let at = along(cx, bar, p.pos);
            cx.tree.bar_scroll_to_handle(bar, at - grip);
        }
        Hook::Release | Hook::Cancel => g.point = -1,
        Hook::Hold => {}
    }
}
