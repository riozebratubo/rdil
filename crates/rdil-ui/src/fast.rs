//! Fast frames (dil.cpp's "Fast frames").
//!
//! A screen that only turns, scales or fades a few items builds a whole frame to show it:
//! every component synced, the tree ticked and walked and its recordings copied. So an
//! animation the compiler proves does nothing but turn, scale or fade items
//! ([`Tree::anim_set_fast`]: a RotationAnimator, ScaleAnimator or OpacityAnimator, or a
//! NumberAnimation on rotation, scale or opacity) asks for its frames with
//! `want_fast_frame`, and while nothing else asks for one, the host draws them with
//! [`fast_frame`]: last frame's draw list, with only the vertices those items drew
//! rewritten -- moved by how their transform moved, faded by how their opacity did.
//!
//! A full frame notes, as it draws each such item, which of the list's vertices it wrote
//! and under what; nothing holding one keeps a paint-cache recording while it runs, so
//! those vertices are always its own. What cannot be rewritten that way -- the item clips
//! inside itself, another moving item is inside it, it is drawn at opacity 0 -- makes
//! `fast_frame` refuse, and the host builds a full frame as before. So does an animation
//! about to start, stop or finish: those say so through the component. And when nothing
//! they move was drawn at all -- a spinner on a page out of view -- a fast frame asks for
//! no more frames for them: the next is whatever else wakes the screen, or the time one of
//! them is due to end.
//!
//! DIL keeps this in one process-wide state; here it is the tree's (`Tree::fast`), and the
//! blocks are named by their index in it rather than by pointer. Not here yet: an
//! animation whose targets native code names as it runs (DIL's `set_fast_native`, for the
//! native controls of R7e), and layers, which the paint side does not have yet.

use crate::Cx;
use crate::animation::AnimId;
use crate::input::Dispatch;
use crate::item::{ItemId, Tree};
use crate::values::{Ctx, Rect, Vec2};
use rdil_render::draw::{ClipRect, DrawList, DrawRecording, DrawVert, Mat2D, RecordMark, ReplaySpan, texture_clock, texture_version};

/// Counted since the tree was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FastCounters {
    /// fast frames drawn
    pub drawn: u64,
    /// asked for and refused: a full frame instead
    pub refused: u64,
    /// ...of which nothing they move was on the screen: no more frames asked for them
    /// until something else draws one
    pub unseen: u64,
}

#[derive(Debug)]
struct FastBlock {
    item: ItemId,
    /// what the animations moving it change: 1 rotation, 2 opacity, 4 scale, 8 a translation
    fields: u8,
    /// render() reached it last frame
    drawn: bool,
    /// ...and what it drew can be rewritten in place
    ok: bool,
    /// another target was drawn inside it, or it inside one
    poisoned: bool,
    /// ...wholly outside its clip, however it turns or fades
    outside: bool,
    v0: usize,
    v1: usize,
    /// the clip it was drawn under
    clip: ClipRect,
    /// the transform in force around it, its own aside
    parent: Mat2D,
    /// the inverse of parent * its own, as it was drawn
    inv_drawn: Mat2D,
    /// its own, as it was drawn
    opacity: f32,
    /// what it drew, as it drew it
    verts: Vec<DrawVert>,
    // A translate block: its recording, where it was replayed, the origin it was drawn at
    // and is at now, its x and y then (px), and its extent.
    translate: bool,
    rec: DrawRecording,
    span: ReplaySpan,
    origin: Vec2,
    at: Vec2,
    px0: f32,
    py0: f32,
    ext: ClipRect,
}

impl FastBlock {
    fn new(item: ItemId) -> FastBlock {
        FastBlock {
            item,
            fields: 0,
            drawn: false,
            ok: false,
            poisoned: false,
            outside: false,
            v0: 0,
            v1: 0,
            clip: ClipRect::default(),
            parent: Mat2D::default(),
            inv_drawn: Mat2D::default(),
            opacity: 1.0,
            verts: Vec::new(),
            translate: false,
            rec: DrawRecording::default(),
            span: ReplaySpan::default(),
            origin: Vec2::default(),
            at: Vec2::default(),
            px0: 0.0,
            py0: 0.0,
            ext: ClipRect::default(),
        }
    }
}

/// Where render() began drawing a target.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FastMark {
    pub(crate) b: Option<usize>,
    cmds: usize,
    passes: usize,
    clip: ClipRect,
    /// drawn at its own opacity 1; fast_block_end() fades it
    pub(crate) full_alpha: bool,
    /// drawn through a recording a fast frame moves (fast_translate_end())
    pub(crate) translate: bool,
    rec_mark: RecordMark,
    origin: Vec2,
}

#[derive(Debug)]
pub(crate) struct FastState {
    /// every fast animation alive
    anims: Vec<AnimId>,
    /// one per target of the last full frame
    blocks: Vec<FastBlock>,
    /// what holds a target: never a recording
    holders: crate::side::ByItem<()>,
    /// targets being drawn, innermost last
    open: Vec<usize>,
    /// what this fast frame's writers moved
    touched: Vec<ItemId>,
    /// what it changed on the screen
    damage: ClipRect,
    /// the draw list's, as the last full frame ended
    serial: u64,
    /// texture_clock() then, or when last found unmoved
    tex_clock: u32,
    ready: bool,
    in_frame: bool,
    /// Between the screen's own frame beginning and ending: its list is the one fast
    /// frames rewrite.
    noting: bool,
    enabled: bool,
    counters: FastCounters,
    display: Rect,
    /// a fast animation asked for the next frame
    wants: bool,
    /// ...and nothing else did: the host may draw it with fast_frame()
    only: bool,
}

impl Default for FastState {
    fn default() -> FastState {
        FastState {
            anims: Vec::new(),
            blocks: Vec::new(),
            holders: Default::default(),
            open: Vec::new(),
            touched: Vec::new(),
            damage: ClipRect::default(),
            serial: 0,
            tex_clock: 0,
            ready: false,
            in_frame: false,
            noting: false,
            // never with the software renderer: a fast frame rewrites the vertices of what
            // moved, and its draw list holds items (rdil-render's `soft`)
            enabled: !cfg!(feature = "soft"),
            counters: FastCounters::default(),
            display: Rect::default(),
            wants: false,
            only: false,
        }
    }
}

/// A premultiplied colour faded by `k`: all four bytes scale together.
fn fast_fade(col: u32, k: f32) -> u32 {
    let mut out = 0u32;
    for shift in [0u32, 8, 16, 24] {
        let v = ((col >> shift) & 0xFF) as f32 * k + 0.5;
        out |= (if v >= 255.0 { 255u32 } else { v as u32 }) << shift;
    }
    out
}

fn grow(r: &mut ClipRect, p: Vec2) {
    r.x0 = if p.x < r.x0 { p.x } else { r.x0 };
    r.y0 = if p.y < r.y0 { p.y } else { r.y0 };
    r.x1 = if p.x > r.x1 { p.x } else { r.x1 };
    r.y1 = if p.y > r.y1 { p.y } else { r.y1 };
}

/// `r` cut to the clip a block was drawn under and to the display.
fn cut(mut r: ClipRect, clip: &ClipRect, d: Rect) -> ClipRect {
    r.x0 = r.x0.max(clip.x0.max(d.x));
    r.y0 = r.y0.max(clip.y0.max(d.y));
    r.x1 = r.x1.min(clip.x1.min(d.x + d.w));
    r.y1 = r.y1.min(clip.y1.min(d.y + d.h));
    r
}

fn join(damage: &mut ClipRect, r: ClipRect) {
    if damage.empty() {
        *damage = r;
    } else {
        damage.x0 = damage.x0.min(r.x0);
        damage.y0 = damage.y0.min(r.y0);
        damage.x1 = damage.x1.max(r.x1);
        damage.y1 = damage.y1.max(r.y1);
    }
}

impl Tree {
    fn fast_block(&self, it: ItemId) -> Option<usize> {
        self.fast.blocks.iter().position(|b| b.item == it)
    }

    fn fast_refuse(&mut self) -> bool {
        self.fast.counters.refused += 1;
        false
    }

    pub(crate) fn fast_register(&mut self, a: AnimId) {
        if !self.fast.anims.contains(&a) {
            self.fast.anims.push(a);
        }
    }

    pub(crate) fn fast_unregister(&mut self, a: AnimId) {
        rdil_core::vecmap::remove_all(&mut self.fast.anims, a);
    }

    /// Whether this frame is a fast one: only what animates is redrawn, and nothing is
    /// built.
    pub fn in_fast_frame(&self) -> bool {
        self.fast.in_frame
    }

    /// A fast animation's writer (generated): `it`'s drawing moved this fast frame.
    pub fn fast_touch(&mut self, it: ItemId) {
        if !self.fast.touched.contains(&it) {
            self.fast.touched.push(it);
        }
    }

    /// An item going away leaves the fast frames.
    pub(crate) fn fast_forget(&mut self, it: ItemId) {
        self.fast.blocks.retain(|b| b.item != it);
        self.fast.holders.remove(&it);
        self.fast.open.clear();
        self.fast.ready = false; // a block may have moved in the vector
    }

    /// The kill switch (DIL_NO_FAST=1): off, every frame is a full one.
    pub fn set_fast_frames(&mut self, on: bool) {
        self.fast.enabled = on && !cfg!(feature = "soft");
        self.fast.ready = false;
    }
    pub fn fast_frames_enabled(&self) -> bool {
        self.fast.enabled
    }
    pub fn fast_counters(&self) -> FastCounters {
        self.fast.counters
    }

    /// What the last fast frame changed on the screen, in framebuffer px: the old and new
    /// bounds of what it rewrote, cut to their clips. Empty when nothing on the screen
    /// moved.
    pub fn fast_frame_damage(&self) -> ClipRect {
        self.fast.damage
    }

    /// A fast animation wants the next frame, which can be a fast one.
    pub fn want_fast_frame(&mut self) {
        self.fast.wants = true;
    }
    /// Takes back this frame's ask.
    pub fn unwant_fast_frame(&mut self) {
        self.fast.wants = false;
    }
    /// What `take_frame_wants` found: (a fast animation asked, the next frame was asked
    /// for by anything else). Kept: the frame that was asked for only by fast animations
    /// may be drawn with [`fast_frame`].
    pub(crate) fn fast_take_wants(&mut self, next: bool) -> bool {
        let fast = std::mem::take(&mut self.fast.wants);
        self.fast.only = fast && !next;
        fast
    }
    /// Whether the frame last asked for was asked for by fast animations alone.
    pub fn fast_only(&self) -> bool {
        self.fast.only
    }

    /// The top of a full frame of the screen's own: the targets, as the animations running
    /// now name them. One started during this frame's build is not among them, and the
    /// next fast frame refuses for it: the full frame after marks it.
    pub fn display_rect(&self) -> Rect {
        self.fast.display
    }

    /// The display a layer is cut to, for a while: a grab draws into a picture of its own
    /// (DIL's set_display() in dil_grab.cpp). Answers the one it replaces.
    pub(crate) fn swap_display(&mut self, r: Rect) -> Rect {
        std::mem::replace(&mut self.fast.display, r)
    }

    pub fn fast_frame_begin(&mut self, display: Rect) {
        self.fast.ready = false;
        self.fast.display = display;
        // What fast frames moved was never marked for repaint: marked now, so no recording
        // made once its animation stops holds an older drawing of it.
        let was: Vec<ItemId> = self.fast.blocks.iter().map(|b| b.item).collect();
        for it in was {
            if let Some(n) = self.get_mut(it) {
                n.fast_target = false;
            }
            self.repaint(it);
        }
        self.fast.blocks.clear();
        self.fast.holders.clear();
        self.fast.open.clear();
        if !self.fast.enabled {
            return;
        }
        self.fast.noting = true;
        for a in self.fast.anims.clone() {
            if !self.anim_running(a) {
                continue;
            }
            let (items, fields) = self.anim_fast_items(a);
            for it in items {
                let b = match self.fast_block(it) {
                    Some(b) => b,
                    None => {
                        self.fast.blocks.push(FastBlock::new(it));
                        if let Some(n) = self.get_mut(it) {
                            n.fast_target = true;
                        }
                        let mut p = self.get(it).and_then(|n| n.parent);
                        while let Some(up) = p {
                            self.fast.holders.insert(up, ());
                            p = self.get(up).and_then(|n| n.parent);
                        }
                        self.fast.blocks.len() - 1
                    }
                };
                self.fast.blocks[b].fields |= fields;
            }
        }
    }

    /// The end of that frame: the list the blocks were noted in.
    pub fn fast_frame_end(&mut self, dl: &DrawList) {
        self.fast.serial = dl.serial();
        self.fast.tex_clock = texture_clock();
        self.fast.ready = self.fast.enabled;
        self.fast.noting = false;
    }

    pub(crate) fn fast_holds(&self, it: ItemId) -> bool {
        !self.fast.holders.is_empty() && self.fast.holders.contains_key(&it)
    }

    /// render() reached a target at opacity 0: nothing drawn, so nothing to rewrite -- and
    /// the next fast frame refuses, in case it fades in.
    pub(crate) fn fast_note_hidden(&mut self, it: ItemId) {
        if let Some(b) = self.fast_block(it) {
            let b = &mut self.fast.blocks[b];
            (b.drawn, b.ok) = (true, false);
        }
    }

    /// render() is about to draw a target: where its drawing starts, and under what.
    /// `layered`: it draws through a layer of its own, which turns and fades the layer's
    /// picture rather than its vertices -- not rewritable.
    pub(crate) fn fast_block_begin(&mut self, it: ItemId, dl: &DrawList, layered: bool) -> FastMark {
        let mut m = FastMark::default();
        let Some(bi) = self.fast_block(it) else { return m };
        {
            let b = &mut self.fast.blocks[bi];
            (b.drawn, b.ok, b.outside) = (true, false, false);
        }
        // Drawn in another window's frame -- a spinner in a popup that is an OS window of
        // its own: not in the list a fast frame rewrites, so fast frames refuse, and full
        // frames keep it moving.
        if !self.fast.noting || layered || self.paint_recording_depth() != 0 {
            return m;
        }
        // Moving items inside each other: the inner one's copy would hold the outer one's
        // old transform. Both refuse.
        if !self.fast.open.is_empty() {
            for o in self.fast.open.clone() {
                self.fast.blocks[o].poisoned = true;
            }
            self.fast.blocks[bi].poisoned = true;
        }
        let transformed = self.transformed(it);
        let b = &mut self.fast.blocks[bi];
        b.parent = *dl.transform();
        b.clip = dl.clip();
        b.v0 = dl.vertex_count();
        b.translate = false;
        // Translated: only that, with nothing turning or scaling it -- a recording only
        // ever moves. Anything else with it is not done here.
        if b.fields & 8 != 0 {
            if b.fields != 8 || !dl.transform_translation_only() || transformed {
                return m;
            }
            m.translate = true;
        }
        m.b = Some(bi);
        m.cmds = dl.commands().len();
        m.passes = dl.passes().len();
        m.clip = dl.clip();
        // Faded by a fast animation: its copy is taken at its own opacity 1.
        m.full_alpha = b.fields & 2 != 0;
        self.fast.open.push(bi);
        m
    }

    pub(crate) fn fast_block_end(&mut self, it: ItemId, dl: &mut DrawList, m: &FastMark) {
        let Some(bi) = m.b else { return };
        self.fast.open.pop();
        let (opacity, own, origin, has_transform) = (self.get(it).map_or(1.0, |n| n.opacity), self.local_transform(it), self.origin_point(it), false);
        let display = self.fast.display;
        let Some(b) = self.fast.blocks.get_mut(bi) else { return };
        b.v1 = dl.vertex_count();

        // Drawn at its own opacity 1 (render()): the copy keeps that, and the list gets
        // its opacity now -- what push_opacity() would have given it, to a level.
        let mut full: Vec<DrawVert> = Vec::new();
        if m.full_alpha {
            let out = dl.vertex_data();
            full.extend_from_slice(&out[b.v0..b.v1]);
            if opacity < 1.0 {
                for v in &mut out[b.v0..b.v1] {
                    v.col = fast_fade(v.col, opacity);
                }
            }
        }

        if b.poisoned {
            return;
        }
        // A layer opened inside it: drawn in a pass of its own, as if untransformed.
        if dl.passes().len() != m.passes {
            return;
        }
        // A clip pushed inside it was turned with it: a rewrite would leave it.
        for k in &dl.commands()[m.cmds.min(dl.commands().len())..] {
            let c = &k.clip;
            if c.x0 != m.clip.x0 || c.y0 != m.clip.y0 || c.x1 != m.clip.x1 || c.y1 != m.clip.y1 || k.pass != 0 {
                return;
            }
        }
        let Some(inv) = (b.parent * own).invert() else { return }; // scaled to nothing: no way back from a point
        b.inv_drawn = inv;
        if m.full_alpha {
            b.opacity = 1.0; // what the copy was drawn at
            std::mem::swap(&mut b.verts, &mut full);
        } else {
            b.opacity = opacity;
            b.verts.clear();
            b.verts.extend_from_slice(&dl.vertices()[b.v0..b.v1]);
        }
        b.ok = true;

        // Turned about its transformOrigin, it stays inside the circle about that point
        // through its farthest vertex -- under a parent that turns and scales evenly, and
        // with no `transform:` of its own moving the point. Wholly outside the clip it was
        // drawn under (a toolbar on a page out of view), no turn and no fade brings it in:
        // nothing it does is seen. Never for a scale, which can grow it.
        let p = b.parent;
        if b.fields & 4 == 0 && !has_transform && (p.a - p.d).abs() < 1e-4 && (p.b + p.c).abs() < 1e-4 {
            let o = p.map(origin);
            let mut r2 = 0.0f32;
            for v in &b.verts {
                let (dx, dy) = (v.pos.x - o.x, v.pos.y - o.y);
                r2 = if dx * dx + dy * dy > r2 { dx * dx + dy * dy } else { r2 };
            }
            let r = r2.sqrt();
            let d = display;
            let x0 = if m.clip.x0 > d.x { m.clip.x0 } else { d.x };
            let y0 = if m.clip.y0 > d.y { m.clip.y0 } else { d.y };
            let x1 = if m.clip.x1 < d.x + d.w { m.clip.x1 } else { d.x + d.w };
            let y1 = if m.clip.y1 < d.y + d.h { m.clip.y1 } else { d.y + d.h };
            b.outside = o.x + r <= x0 || o.x - r >= x1 || o.y + r <= y0 || o.y - r >= y1;
        }
    }

    /// A translate block's drawing goes into a recording. While it is made, what is under
    /// it is "inside a recording": a paint cache there is not culled, and a target inside
    /// it is not a block of its own.
    pub(crate) fn fast_translate_begin(&mut self, dl: &mut DrawList, m: &mut FastMark, origin: Vec2) {
        m.origin = origin;
        m.rec_mark = dl.record_begin();
        self.paint_recording_push();
    }

    pub(crate) fn fast_translate_end(&mut self, it: ItemId, dl: &mut DrawList, m: &FastMark) -> bool {
        let watch = self.paint_recording_pop();
        self.fast.open.pop();
        let Some(bi) = m.b else { return false };
        let (x, y) = self.get(it).map_or((0.0, 0.0), |n| (n.x, n.y));
        let b = &mut self.fast.blocks[bi];
        if !dl.record_end(&m.rec_mark, m.origin, &mut b.rec) {
            return false; // the list is as it was; the caller paints it
        }
        b.span = dl.replay_fixed(&b.rec, m.origin);
        b.v1 = dl.vertex_count();
        (b.origin, b.at) = (m.origin, m.origin);
        (b.px0, b.py0) = (x, y);
        b.ext = crate::paint::extent(&b.rec);
        b.translate = true;
        b.ok = !b.poisoned;
        self.note_watch_list(&watch);
        true
    }

    /// Whether a texture the kept list samples was rewritten since `clock`: a popup's or a
    /// Window's frame, drawn between this list and its fast frame, can wipe a font atlas
    /// page or give a gradient's ramp row to another gradient, and the list would then
    /// draw that page's or row's new pixels.
    fn fast_textures_moved(dl: &DrawList, clock: u32) -> bool {
        let newer = |t: u32| t != 0 && (texture_version(t).wrapping_sub(clock) as i32) > 0;
        dl.commands().iter().any(|c| newer(c.tex)) || dl.customs().iter().any(|ce| ce.tex.iter().any(|&t| newer(t)))
    }
}

/// Draws this frame by stepping the fast animations by `c.dt` and rewriting what they move
/// in last frame's draw list. False, with nothing changed, when it cannot: the host then
/// builds a full frame. `d` is the screen's dispatcher: a fast animation's writer is a
/// `Fire` into the component, as every write is (D27).
pub fn fast_frame(cx: &mut Cx, dl: &mut DrawList, c: &Ctx, d: Dispatch<'_>) -> bool {
    cx.count_frame();
    cx.tree.fast.damage = ClipRect::default();
    if !cx.tree.fast.enabled || !cx.tree.fast.ready || cx.tree.fast.anims.is_empty() || dl.serial() != cx.tree.fast.serial {
        return cx.tree.fast_refuse();
    }
    if texture_clock() != cx.tree.fast.tex_clock {
        if Tree::fast_textures_moved(dl, cx.tree.fast.tex_clock) {
            return cx.tree.fast_refuse();
        }
        cx.tree.fast.tex_clock = texture_clock(); // only others moved: no need to look again
    }
    let ms = c.dt * 1000.0;
    let anims = cx.tree.fast.anims.clone();
    let mut any = false;
    for &a in &anims {
        if !cx.tree.anim_running(a) {
            continue;
        }
        if !cx.tree.anim_fast_steppable(a, ms) {
            return cx.tree.fast_refuse();
        }
        if cx.tree.anim_paused(a) {
            continue;
        }
        let (items, _) = cx.tree.anim_fast_items(a);
        if cx.tree.anim_fast_native(a) && items.is_empty() {
            return cx.tree.fast_refuse(); // nothing it can move this way now
        }
        any = true;
        for it in items {
            let ok = cx.tree.fast_block(it).is_some_and(|b| {
                let b = &cx.tree.fast.blocks[b];
                !(b.drawn && !b.ok)
            });
            if !ok {
                return cx.tree.fast_refuse();
            }
        }
    }
    if !any {
        return cx.tree.fast_refuse();
    }

    cx.tree.fast.in_frame = true;
    cx.tree.fast.touched.clear();
    for &a in &anims {
        if cx.tree.anim_running(a) && !cx.tree.anim_paused(a) {
            crate::animation::tick(cx, &mut *d, a, c, true);
            if cx.tree.anim_fast_native(a) {
                crate::nav::stack_fast_apply(cx, &mut *d, a); // a native one moves what it names
            }
        }
    }
    cx.tree.fast.in_frame = false;

    let display = cx.tree.fast.display;
    let mut seen = false;
    for it in std::mem::take(&mut cx.tree.fast.touched) {
        // Not drawn last frame -- what holds it did not draw it -- so nothing on the
        // screen moves.
        let Some(bi) = cx.tree.fast_block(it) else { continue };
        {
            let b = &cx.tree.fast.blocks[bi];
            if !b.drawn || !b.ok || b.outside {
                continue;
            }
        }
        seen = true;
        let (x, y, opacity, own) = (cx.tree.get(it).map_or(0.0, |n| n.x), cx.tree.get(it).map_or(0.0, |n| n.y), cx.tree.get(it).map_or(1.0, |n| n.opacity), cx.tree.local_transform(it));
        let fast = &mut cx.tree.fast;
        let b = &mut fast.blocks[bi];
        if b.translate {
            // Moved by how far its x and y have, to whole pixels (no glyph lands between
            // two), its recording placed there in the list.
            let to = Vec2::new(b.origin.x + (x - b.px0).round(), b.origin.y + (y - b.py0).round());
            if to.x == b.at.x && to.y == b.at.y {
                continue;
            }
            let r = ClipRect { x0: b.at.x.min(to.x) + b.ext.x0 - 1.0, y0: b.at.y.min(to.y) + b.ext.y0 - 1.0, x1: b.at.x.max(to.x) + b.ext.x1 + 1.0, y1: b.at.y.max(to.y) + b.ext.y1 + 1.0 };
            dl.move_replayed(&b.rec, &b.span, to);
            b.at = to;
            let r = cut(r, &b.clip, display);
            if !r.empty() {
                join(&mut fast.damage, r);
            }
            continue;
        }
        let now = b.parent * own;
        let mv = now * b.inv_drawn;
        // Grown past what it was drawn at: its curves were cut into as few segments, and
        // its fringe made as thin, as that size needed, and scaled up they show as corners
        // and smears. Left as it is, and the next frame is a full one, which draws it
        // again at its size. Smaller is fine.
        if mv.length_scale() > 1.15 {
            fast.ready = false;
            continue;
        }
        let k = if b.opacity > 0.0 { opacity / b.opacity } else { 1.0 };
        let (turn, fade) = (!mv.identity(), k != 1.0);
        // The damage: where it was drawn and where it is drawn now, a pixel over for the
        // fringe, inside its clip and the display.
        let mut was = ClipRect { x0: 1e30, y0: 1e30, x1: -1e30, y1: -1e30 };
        let mut now_at = was;
        let out = dl.vertex_data();
        for (i, src) in b.verts.iter().enumerate() {
            let mut v = *src;
            if turn {
                v.pos = mv.map(v.pos);
            }
            if fade {
                v.col = fast_fade(v.col, k);
            }
            let Some(at) = out.get_mut(b.v0 + i) else { break };
            grow(&mut was, at.pos);
            grow(&mut now_at, v.pos);
            *at = v;
        }
        if b.verts.is_empty() {
            continue;
        }
        let r = ClipRect { x0: was.x0.min(now_at.x0) - 1.0, y0: was.y0.min(now_at.y0) - 1.0, x1: was.x1.max(now_at.x1) + 1.0, y1: was.y1.max(now_at.y1) + 1.0 };
        let r = cut(r, &b.clip, display);
        if r.empty() {
            continue;
        }
        join(&mut fast.damage, r);
    }
    cx.tree.fast.counters.drawn += 1;

    // Nothing they move is on the screen -- a spinner on a page out of view: no frames for
    // them at all, until something else draws one (and finds them drawn again) or one is
    // due to end, which its component says.
    if !seen {
        cx.tree.unwant_fast_frame();
        let mut soonest = -1.0f32;
        for &a in &anims {
            if cx.tree.anim_running(a) && !cx.tree.anim_paused(a) {
                let rest = cx.tree.anim_fast_rest_ms(a);
                if rest >= 0.0 && (soonest < 0.0 || rest < soonest) {
                    soonest = rest;
                }
            }
        }
        if soonest >= 0.0 {
            cx.tree.want_frame_at(c.time + soonest as f64 / 1000.0);
        }
        cx.tree.fast.counters.unseen += 1;
    }
    true
}
