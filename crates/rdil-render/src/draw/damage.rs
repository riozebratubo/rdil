//! Partial redraw and kept layers (dil_draw.cpp 2400..2983): the damage tracker, layer
//! keys, matching last frame's layer textures, and the colour under a point.

use super::*;

const MIX: u64 = 0x9E37_79B9_7F4A_7C15;

/// A 64-bit mix a word at a time (DIL's KeyHash): compared with last frame's, never stored.
#[derive(Clone, Copy)]
struct KeyHash {
    h: u64,
}

impl KeyHash {
    fn new() -> KeyHash {
        KeyHash { h: MIX }
    }
    fn u(&mut self, v: u64) {
        self.h ^= v.wrapping_add(MIX).wrapping_add(self.h << 6).wrapping_add(self.h >> 2);
        self.h = self.h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        self.h ^= self.h >> 31;
    }
    fn f(&mut self, v: f32) {
        self.u(v.to_bits() as u64);
    }
    /// A position to a 64th of a pixel; one no int holds goes in as its bits.
    fn q32(v: f32) -> i32 {
        let t = v * 64.0;
        if !(t > -2.0e9 && t < 2.0e9) {
            return v.to_bits() as i32;
        }
        f2i(t + if t < 0.0 { -0.5 } else { 0.5 })
    }
    fn q(&mut self, v: f32) {
        self.u(Self::q32(v) as i64 as u64);
    }
    /// A point from (ox, oy), to a 64th of a pixel, as one word.
    fn point(x: f32, y: f32, ox: f32, oy: f32) -> u64 {
        Self::q32(x - ox) as u32 as u64 | ((Self::q32(y - oy) as u32 as u64) << 32)
    }
    /// Item `i` of a command of `kind` (the `soft` feature's list, DIL's item_key()):
    /// where it is from (ox, oy) as a vertex's is, and the box it draws inside.
    fn item(&mut self, dl: &DrawList, kind: ItemKind, i: usize, ox: f32, oy: f32) -> ClipRect {
        match kind {
            ItemKind::Rects => {
                let r = &dl.item_rects()[i];
                self.u(Self::point(r.x0, r.y0, ox, oy));
                self.u(Self::point(r.x1, r.y1, ox, oy) ^ (r.col as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
                ClipRect::new(r.x0, r.y0, r.x1, r.y1)
            }
            ItemKind::Quads => {
                let q = &dl.item_quads()[i];
                let uv0 = q.u0.to_bits() as u64 | ((q.v0.to_bits() as u64) << 32);
                let uv1 = q.u1.to_bits() as u64 | ((q.v1.to_bits() as u64) << 32);
                self.u(Self::point(q.x0, q.y0, ox, oy) ^ uv0.wrapping_mul(MIX));
                self.u(Self::point(q.x1, q.y1, ox, oy) ^ (uv1 ^ ((q.col as u64) << 21)).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
                ClipRect::new(q.x0, q.y0, q.x1, q.y1)
            }
            ItemKind::Shapes => {
                let s = &dl.item_shapes()[i];
                self.u(s.kind as u64 | ((s.col as u64) << 8) | (((s.brush >= 0) as u64) << 40) | ((s.even_odd as u64) << 41));
                self.q(s.x0 - ox);
                self.q(s.y0 - oy);
                self.q(s.x1 - ox);
                self.q(s.y1 - oy);
                if s.kind == ShapeKind::RoundRect {
                    for r in s.r {
                        self.f(r);
                    }
                    self.f(s.border);
                    self.u(s.border_col as u64);
                } else {
                    self.u(s.count as u64);
                    let pts = dl.item_points();
                    let (first, n) = (s.first as usize, s.count as usize);
                    if first + n <= pts.len() {
                        for p in &pts[first..first + n] {
                            self.u(Self::point(p.x, p.y, ox, oy));
                        }
                    }
                }
                if s.brush >= 0
                    && let Some(br) = dl.item_brushes().get(s.brush as usize)
                {
                    self.f(br.tx);
                    self.f(br.ty);
                    self.f(br.t0 + br.tx * ox + br.ty * oy);
                    let (first, n) = (br.first as usize, br.count as usize);
                    if first + n <= dl.item_stops().len() {
                        for st in &dl.item_stops()[first..first + n] {
                            self.f(st.at);
                            self.u(st.col as u64);
                        }
                    }
                }
                // a pixel each way: the edge's coverage reaches the pixels it crosses
                ClipRect::new(s.x0 - 1.0, s.y0 - 1.0, s.x1 + 1.0, s.y1 + 1.0)
            }
            ItemKind::Mesh => ClipRect::default(),
        }
    }
    fn uvmap(&mut self, dl: &DrawList, c: &DrawCmd) {
        self.u(c.kind as u64 | ((c.uvmap as u16 as u64) << 8));
        if c.uvmap >= 0
            && let Some(m) = dl.item_uvmaps().get(c.uvmap as usize)
        {
            for v in [m.a, m.b, m.c, m.d, m.tx, m.ty] {
                self.f(v);
            }
        }
    }
    fn bytes(&mut self, d: &[u8]) {
        let mut s = d;
        while s.len() >= 8 {
            self.u(u64::from_le_bytes(s[..8].try_into().expect("8 bytes")));
            s = &s[8..];
        }
        let mut w = [0u8; 8];
        w[..s.len()].copy_from_slice(s);
        self.u(u64::from_le_bytes(w) ^ ((s.len() as u64) << 56));
    }
    /// As bytes() of the floats' bits, eight bytes a word, with nothing allocated: this
    /// runs for every command drawn through a variant, every frame.
    fn params(&mut self, vp: &VariantParams) {
        let mut pairs = vp.p.chunks_exact(2);
        for c in &mut pairs {
            self.u(c[0].to_bits() as u64 | ((c[1].to_bits() as u64) << 32));
        }
        match pairs.remainder() {
            [last] => self.u(last.to_bits() as u64 ^ (4u64 << 56)),
            _ => self.u(0),
        }
    }
    fn vert(&mut self, v: &DrawVert) {
        let p = v.pos.x.to_bits() as u64 | ((v.pos.y.to_bits() as u64) << 32);
        let t = v.uv.x.to_bits() as u64 | ((v.uv.y.to_bits() as u64) << 32);
        self.u(p.wrapping_mul(MIX) ^ (t ^ ((v.col as u64) << 21)).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    }
    fn vert_from(&mut self, v: &DrawVert, ox: f32, oy: f32) {
        let p = Self::q32(v.pos.x - ox) as u32 as u64 | ((Self::q32(v.pos.y - oy) as u32 as u64) << 32);
        let t = v.uv.x.to_bits() as u64 | ((v.uv.y.to_bits() as u64) << 32);
        self.u(p.wrapping_mul(MIX) ^ (t ^ ((v.col as u64) << 21)).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    }
}

const TILE: i32 = 32;
const HIST: usize = 4;
const SKIP: i32 = 3;
const BUSY_SHARE: f32 = 0.6;

/// What changed on the screen from one frame to the next, from the draw lists themselves:
/// each triangle hashed into the 32-pixel tiles its box covers.
#[derive(Clone, Debug, Default)]
pub struct DamageTracker {
    tw: i32,
    th: i32,
    w: i32,
    h: i32,
    clear: u32,
    have: bool,
    prev: Vec<u64>,
    cur: Vec<u64>,
    hist: [ClipRect; HIST],
    hist_full: [bool; HIST],
    hist_n: usize,
    skip_left: i32,
    stale: bool,
}

/// One frame's layers, worked out once for whoever asks: which commands each pass holds
/// (`of_pass`), which command draws each pass back (`back_by`, -1: none) and every layer's
/// key. The damage tracker needs them to say what changed and a backend to say which
/// layers it can keep, and each used to work them out for itself -- every vertex of every
/// layer hashed twice a frame, into vectors made anew each time.
///
/// `made`, `hit` and `levels` are a backend's own for the frame it draws (which target each
/// pass ended up in, which layers are last frame's, the depths there are): here so a frame
/// allocates nothing.
#[derive(Debug, Default)]
pub struct LayerPlan {
    pub of_pass: Vec<Vec<i32>>,
    pub back_by: Vec<i32>,
    pub key: Vec<u64>,
    pub made: Vec<i32>,
    pub hit: Vec<bool>,
    pub levels: Vec<i32>,
    /// match_layers_in()'s own
    next: Vec<CachedLayerSlot>,
    taken: Vec<bool>,
    /// left by DamageTracker::frame() for the backend that draws the list next
    fresh: bool,
    /// what it was worked out from: the list, how many lists had begun, the textures'
    /// clock, and the list's sizes
    stamp: (usize, u64, u32, [usize; 4]),
}

thread_local! {
    /// the frame thread's plan, kept between frames (taken while it is used)
    static PLAN: std::cell::RefCell<LayerPlan> = std::cell::RefCell::new(LayerPlan::default());
}

impl LayerPlan {
    fn stamp_of(dl: &DrawList) -> (usize, u64, u32, [usize; 4]) {
        (std::ptr::from_ref(dl) as usize, draw_list_begins(), texture_clock(), [dl.vertices().len(), dl.indices().len(), dl.commands().len(), dl.passes().len()])
    }

    fn build(&mut self, dl: &DrawList) {
        let n = dl.passes().len();
        if self.of_pass.len() < n {
            self.of_pass.resize(n, Vec::new());
        }
        for v in self.of_pass.iter_mut().take(n) {
            v.clear();
        }
        self.back_by.clear();
        self.back_by.resize(n, -1);
        for (ci, c) in dl.commands().iter().enumerate() {
            if c.pass >= 0 && (c.pass as usize) < n {
                self.of_pass[c.pass as usize].push(ci as i32);
            }
            if c.tex_pass > 0 && (c.tex_pass as usize) < n {
                self.back_by[c.tex_pass as usize] = ci as i32;
            }
        }
        // (one pass is the screen alone: no layer, no key but its 0)
        if n > 1 {
            layer_keys_with(dl, &self.of_pass, &self.back_by, &mut self.key, &mut self.levels);
        } else {
            self.key.clear();
            self.key.resize(n, 0);
        }
        self.stamp = Self::stamp_of(dl);
    }
}

/// The plan of `dl`, for a backend about to draw it: what [`DamageTracker::frame`] worked
/// out a moment ago when that was this list, begun no more since, with the textures as they
/// were (another window's list lives at the same address, and an atlas page written between
/// the two has another version) -- worked out now otherwise. `made` is -1 and `hit` false
/// for every pass, `levels` filled. Handed back with [`give_layer_plan`] when the frame is
/// drawn, so the next one finds its vectors.
pub fn take_layer_plan(dl: &DrawList) -> LayerPlan {
    let mut p = PLAN.take();
    if !(p.fresh && p.stamp == LayerPlan::stamp_of(dl)) {
        p.build(dl);
    }
    p.fresh = false; // for one drawing: the list may be written again after it
    let n = dl.passes().len();
    p.made.clear();
    p.made.resize(n, -1);
    p.hit.clear();
    p.hit.resize(n, false);
    pass_levels(dl.passes(), &mut p.levels);
    p
}

pub fn give_layer_plan(mut plan: LayerPlan) {
    plan.fresh = false;
    PLAN.set(plan);
}

impl DamageTracker {
    fn push_hist(&mut self, r: ClipRect, full: bool) {
        for i in (1..HIST).rev() {
            self.hist[i] = self.hist[i - 1];
            self.hist_full[i] = self.hist_full[i - 1];
        }
        self.hist[0] = r;
        self.hist_full[0] = full;
        if self.hist_n < HIST {
            self.hist_n += 1;
        }
    }

    /// This frame's damage, (rect, full): the box of the tiles that changed.
    pub fn frame(&mut self, dl: &DrawList, fb_w: i32, fb_h: i32, clear: u32) -> (ClipRect, bool) {
        let _t = rdil_core::trace::scope("damage");
        let tw = (fb_w + TILE - 1) / TILE;
        let th = (fb_h + TILE - 1) / TILE;
        let full = !self.have || fb_w != self.w || fb_h != self.h || clear != self.clear || tw <= 0 || th <= 0;
        self.w = fb_w;
        self.h = fb_h;
        self.tw = tw;
        self.th = th;
        self.clear = clear;
        // busy: everything, unhashed
        if !full && self.skip_left > 0 {
            self.skip_left -= 1;
            self.stale = true;
            let all = ClipRect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
            self.push_hist(all, false);
            return (all, false);
        }
        self.cur.clear();
        self.cur.resize(tw.max(0) as usize * th.max(0) as usize, MIX);
        let cmds = dl.commands();
        let vtx = dl.vertices();
        let idx = dl.indices();
        // the layers drawn back are part of what is drawn: their keys say what they hold.
        // Worked out once, and left for the backend that draws this list next (LayerPlan).
        let mut plan = PLAN.take();
        plan.build(dl);
        plan.fresh = true;
        let keys = &plan.key;
        let lo = |p: f32, q: f32| if p < q { p } else { q };
        let hi = |p: f32, q: f32| if p > q { p } else { q };
        for c in cmds {
            if c.pass != 0 || c.elem_count == 0 {
                continue;
            }
            let mut s = KeyHash::new();
            s.f(c.clip.x0);
            s.f(c.clip.y0);
            s.f(c.clip.x1);
            s.f(c.clip.y1);
            s.u(c.tex as u64);
            s.u(texture_version(c.tex) as u64);
            s.u(c.sampler as u64 | ((c.blend as u64) << 8) | ((c.variant as u64) << 16) | ((c.stencil as u64) << 24));
            if c.variant != Variant::None && c.vparams >= 0 && (c.vparams as usize) < dl.variant_params().len() {
                s.params(&dl.variant_params()[c.vparams as usize]);
            }
            if c.tex_pass > 0 && (c.tex_pass as usize) < keys.len() {
                s.u(keys[c.tex_pass as usize]);
            }
            if c.tex1.is_some() {
                let sp = dl.pass_of(c.tex1);
                if sp > 0 && (sp as usize) < keys.len() {
                    s.u(keys[sp as usize]);
                }
            }
            let (cx0, cy0) = (c.clip.x0.max(0.0), c.clip.y0.max(0.0));
            let (cx1, cy1) = (c.clip.x1.min(fb_w as f32), c.clip.y1.min(fb_h as f32));
            if cx1 <= cx0 || cy1 <= cy0 {
                continue;
            }
            // an item for a triangle: hashed into the tiles its box covers
            if cfg!(feature = "soft") && c.kind != ItemKind::Mesh {
                s.uvmap(dl, c);
                for i in c.idx_offset..c.idx_offset + c.elem_count {
                    let mut t = s;
                    let b = t.item(dl, c.kind, i as usize, 0.0, 0.0);
                    let (x0, y0, x1, y1) = (hi(b.x0, cx0), hi(b.y0, cy0), lo(b.x1, cx1), lo(b.y1, cy1));
                    if !(x1 > x0 && y1 > y0) {
                        continue;
                    }
                    let (tx0, ty0) = (f2i(x0 / TILE as f32), f2i(y0 / TILE as f32));
                    let (tx1, ty1) = (f2i((x1 - 0.001) / TILE as f32), f2i((y1 - 0.001) / TILE as f32));
                    let mut ty = ty0;
                    while ty <= ty1 && ty < th {
                        let mut tx = tx0;
                        while tx <= tx1 && tx < tw {
                            let v = &mut self.cur[ty as usize * tw as usize + tx as usize];
                            *v ^= t.h.wrapping_add(MIX).wrapping_add(*v << 6).wrapping_add(*v >> 2);
                            *v = v.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                            tx += 1;
                        }
                        ty += 1;
                    }
                }
                continue;
            }
            let mut k = c.idx_offset;
            while k + 2 < c.idx_offset + c.elem_count {
                let (a, b, d) = (&vtx[idx[k as usize] as usize], &vtx[idx[k as usize + 1] as usize], &vtx[idx[k as usize + 2] as usize]);
                k += 3;
                let (mut x0, mut x1) = (lo(lo(a.pos.x, b.pos.x), d.pos.x), hi(hi(a.pos.x, b.pos.x), d.pos.x));
                let (mut y0, mut y1) = (lo(lo(a.pos.y, b.pos.y), d.pos.y), hi(hi(a.pos.y, b.pos.y), d.pos.y));
                x0 = hi(x0, cx0);
                y0 = hi(y0, cy0);
                x1 = lo(x1, cx1);
                y1 = lo(y1, cy1);
                if !(x1 > x0 && y1 > y0) {
                    continue;
                }
                let mut t = s;
                t.vert(a);
                t.vert(b);
                t.vert(d);
                let (tx0, ty0) = (f2i(x0 / TILE as f32), f2i(y0 / TILE as f32));
                let (tx1, ty1) = (f2i((x1 - 0.001) / TILE as f32), f2i((y1 - 0.001) / TILE as f32));
                let mut ty = ty0;
                while ty <= ty1 && ty < th {
                    let mut tx = tx0;
                    while tx <= tx1 && tx < tw {
                        let v = &mut self.cur[ty as usize * tw as usize + tx as usize];
                        *v ^= t.h.wrapping_add(MIX).wrapping_add(*v << 6).wrapping_add(*v >> 2);
                        *v = v.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                        tx += 1;
                    }
                    ty += 1;
                }
            }
        }
        PLAN.set(plan);
        let mut out = ClipRect::default();
        if full {
            out = ClipRect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
            self.stale = false;
        } else {
            let (mut bx0, mut by0, mut bx1, mut by1) = (tw, th, -1, -1);
            for ty in 0..th {
                for tx in 0..tw {
                    let i = ty as usize * tw as usize + tx as usize;
                    if self.cur[i] == self.prev[i] {
                        continue;
                    }
                    bx0 = bx0.min(tx);
                    by0 = by0.min(ty);
                    bx1 = bx1.max(tx);
                    by1 = by1.max(ty);
                }
            }
            if bx1 >= 0 {
                out = ClipRect::new((bx0 * TILE) as f32, (by0 * TILE) as f32, (((bx1 + 1) * TILE) as f32).min(fb_w as f32), (((by1 + 1) * TILE) as f32).min(fb_h as f32));
            }
            if self.stale {
                out = ClipRect::new(0.0, 0.0, fb_w as f32, fb_h as f32);
                self.stale = false;
            } else if !out.empty() && fb_w > 0 && fb_h > 0 && (out.x1 - out.x0) * (out.y1 - out.y0) >= BUSY_SHARE * fb_w as f32 * fb_h as f32 {
                self.skip_left = SKIP;
            }
        }
        std::mem::swap(&mut self.prev, &mut self.cur);
        self.have = true;
        self.push_hist(out, full);
        (out, full)
    }

    /// A frame whose damage is already known (a fast frame's).
    pub fn known(&mut self, changed: ClipRect) -> (ClipRect, bool) {
        // the list was written in place since the last frame(): its plan is no longer its own
        PLAN.with_borrow_mut(|p| p.fresh = false);
        let full = !self.have || self.tw <= 0 || self.th <= 0;
        let mut out = ClipRect::default();
        if full {
            out = ClipRect::new(0.0, 0.0, self.w as f32, self.h as f32);
        } else if !changed.empty() {
            let t = TILE as f32;
            let tx0 = f2i(0.0f32.max((changed.x0 / t).floor()));
            let ty0 = f2i(0.0f32.max((changed.y0 / t).floor()));
            let tx1 = f2i(((self.tw - 1) as f32).min(((changed.x1 - 0.001) / t).floor()));
            let ty1 = f2i(((self.th - 1) as f32).min(((changed.y1 - 0.001) / t).floor()));
            if tx1 >= tx0 && ty1 >= ty0 {
                for ty in ty0..=ty1 {
                    for tx in tx0..=tx1 {
                        self.prev[ty as usize * self.tw as usize + tx as usize] = 0;
                    }
                }
                out = ClipRect::new((tx0 * TILE) as f32, (ty0 * TILE) as f32, (((tx1 + 1) * TILE) as f32).min(self.w as f32), (((ty1 + 1) * TILE) as f32).min(self.h as f32));
            }
        }
        self.push_hist(out, full);
        (out, full)
    }

    /// What a target last drawn `age` frames ago is missing.
    pub fn for_age(&self, age: i32) -> (ClipRect, bool) {
        let all = ClipRect::new(0.0, 0.0, self.w as f32, self.h as f32);
        if age <= 0 || age as usize > self.hist_n {
            return (all, true);
        }
        let mut u = ClipRect::default();
        for i in 0..age as usize {
            if self.hist_full[i] {
                return (all, true);
            }
            let r = self.hist[i];
            if r.empty() {
                continue;
            }
            if u.empty() {
                u = r;
            } else {
                u.x0 = u.x0.min(r.x0);
                u.y0 = u.y0.min(r.y0);
                u.x1 = u.x1.max(r.x1);
                u.y1 = u.y1.max(r.y1);
            }
        }
        (u, false)
    }

    /// The frame just worked out was not shown: it leaves the history.
    pub fn not_shown(&mut self) {
        for i in 0..HIST - 1 {
            self.hist[i] = self.hist[i + 1];
            self.hist_full[i] = self.hist_full[i + 1];
        }
        if self.hist_n > 0 {
            self.hist_n -= 1;
        }
    }

    /// Forget the last frame: the next is full.
    pub fn reset(&mut self) {
        self.have = false;
        self.hist_n = 0;
        self.skip_left = 0;
        self.stale = false;
    }
}

/// One frame's damage, in the order every host asks for it (DIL's dil_host_loop.h,
/// FrameDamage):
///
/// - [`FrameDamage::begin`]: what changed since the frame shown last. `unchanged()`: the
///   screen already shows this frame -- `skipped()`, and the host neither draws nor shows it;
/// - [`FrameDamage::age`]: what the target about to be drawn into is missing, from how many
///   frames ago it was last drawn (EGL's buffer age, a swap chain's rotation; 0 for
///   unknown): `need`, or `all`;
/// - [`FrameDamage::draw_begin`] / [`FrameDamage::draw_end`] around the backend's render():
///   only `need` is drawn when the target kept the rest;
/// - [`FrameDamage::dirty`]: what to tell the compositor changed, None for all of it.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameDamage {
    pub changed: ClipRect,
    pub need: ClipRect,
    pub all: bool,
}

impl FrameDamage {
    /// `fast`: the frame is a fast one, whose damage is known (`fast_damage`) -- a full one
    /// hashes the list to find it.
    pub fn begin(tracker: &mut DamageTracker, fast: Option<ClipRect>, dl: &DrawList, w: i32, h: i32, key: u32) -> FrameDamage {
        let (changed, all) = match fast {
            Some(known) => tracker.known(known),
            None => tracker.frame(dl, w, h, key),
        };
        FrameDamage { changed, need: changed, all }
    }

    pub fn unchanged(&self) -> bool {
        !self.all && self.changed.empty()
    }

    /// The frame worked out is not drawn or shown: it leaves the history.
    pub fn skipped(&self, tracker: &mut DamageTracker) {
        tracker.not_shown();
    }

    pub fn age(&mut self, tracker: &DamageTracker, buffer_age: i32) {
        if !self.all {
            (self.need, self.all) = tracker.for_age(buffer_age);
        }
    }

    /// The share of a w x h target that is drawn, 0..1.
    pub fn share(&self, w: i32, h: i32) -> f64 {
        if self.all || w <= 0 || h <= 0 {
            return 1.0;
        }
        f64::from((self.need.x1 - self.need.x0) * (self.need.y1 - self.need.y0)) / (f64::from(w) * f64::from(h))
    }

    /// `clear`: the colour the backend clears the damage to first (straight RGBA, 0..1), or
    /// None when the host has cleared it itself.
    pub fn draw_begin(&self, clear: Option<[f32; 4]>) {
        let (partial, damage) = (!self.all, self.need);
        set_draw_shared(|s| {
            s.partial = partial;
            s.damage = damage;
            s.partial_clear = clear.is_some();
            if let Some(c) = clear {
                s.clear = c;
            }
        });
    }

    pub fn draw_end(&self) {
        set_draw_shared(|s| {
            s.partial = false;
            s.partial_clear = true;
        });
    }

    pub fn dirty(&self) -> Option<&ClipRect> {
        (!self.all).then_some(&self.changed)
    }
}

/// Every layer's key, deepest first.
pub fn layer_keys(dl: &DrawList, of_pass: &[Vec<i32>], back_by: &[i32], key: &mut Vec<u64>) {
    layer_keys_with(dl, of_pass, back_by, key, &mut Vec::new());
}

/// The same, with the depths' vector handed in (kept by the caller: nothing allocated).
fn layer_keys_with(dl: &DrawList, of_pass: &[Vec<i32>], back_by: &[i32], key: &mut Vec<u64>, levels: &mut Vec<i32>) {
    let passes = dl.passes();
    let cmds = dl.commands();
    let vtx = dl.vertices();
    let idx = dl.indices();
    key.clear();
    key.resize(passes.len(), 0);
    pass_levels(passes, levels);
    for &level in levels.iter() {
        for pi in 1..passes.len() {
            if passes[pi].depth != level {
                continue;
            }
            let mut h = KeyHash::new();
            let bx = passes[pi].box_;
            let (ox, oy) = (bx.x0.floor(), bx.y0.floor());
            h.f(bx.x0 - ox);
            h.f(bx.y0 - oy);
            h.f(bx.x1 - bx.x0);
            h.f(bx.y1 - bx.y0);
            h.u(passes[pi].tex_w as i64 as u64);
            h.u(passes[pi].tex_h as i64 as u64);
            h.u(passes[pi].mipmap as u64);
            let bb = passes[pi].back_box;
            h.q(bb.x0 - ox);
            h.q(bb.y0 - oy);
            h.q(bb.x1 - ox);
            h.q(bb.y1 - oy);
            if pi < of_pass.len() {
                for &ci in &of_pass[pi] {
                    let c = &cmds[ci as usize];
                    if c.elem_count == 0 {
                        continue;
                    }
                    h.q(c.clip.x0 - ox);
                    h.q(c.clip.y0 - oy);
                    h.q(c.clip.x1 - ox);
                    h.q(c.clip.y1 - oy);
                    h.u(c.tex as u64);
                    h.u(texture_version(c.tex) as u64);
                    h.u(c.sampler as u64);
                    h.u(c.blend as u64);
                    h.u(c.stencil as u64);
                    if c.tex_pass >= 0 && (c.tex_pass as usize) < key.len() {
                        h.u(key[c.tex_pass as usize]);
                    }
                    if c.variant != Variant::None {
                        h.u(c.variant as u64);
                        if c.vparams >= 0 && (c.vparams as usize) < dl.variant_params().len() {
                            h.params(&dl.variant_params()[c.vparams as usize]);
                        }
                    }
                    if c.tex1.is_some() {
                        let sp = dl.pass_of(c.tex1);
                        if sp > 0 && (sp as usize) < key.len() {
                            h.u(key[sp as usize]);
                        }
                    }
                    if cfg!(feature = "soft") && c.kind != ItemKind::Mesh {
                        h.u(((c.kind as u64) << 32) | c.elem_count as u64);
                        h.uvmap(dl, c);
                        for i in c.idx_offset..c.idx_offset + c.elem_count {
                            h.item(dl, c.kind, i as usize, ox, oy);
                        }
                        continue;
                    }
                    let (from, to) = (c.idx_offset as usize, (c.idx_offset + c.elem_count) as usize);
                    let (mut lo, mut hi) = (idx[from], idx[from]);
                    for &i in &idx[from..to] {
                        lo = lo.min(i);
                        hi = hi.max(i);
                    }
                    h.u(c.elem_count as u64);
                    let mut k = from;
                    while k + 1 < to {
                        h.u((idx[k] - lo) as u64 | (((idx[k + 1] - lo) as u64) << 32));
                        k += 2;
                    }
                    if k < to {
                        h.u((idx[k] - lo) as u64);
                    }
                    let mut v = lo;
                    while v <= hi && (v as usize) < vtx.len() {
                        h.vert_from(&vtx[v as usize], ox, oy);
                        v += 1;
                    }
                }
            }
            if pi < back_by.len() && back_by[pi] >= 0 {
                let fx = cmds[back_by[pi] as usize].effect;
                h.u(fx.kind as u64);
                h.f(fx.radius);
                h.f(fx.offset_x);
                h.f(fx.offset_y);
                h.u(fx.color as u64);
                h.f(fx.amount);
                if fx.kind == EffectKind::Custom {
                    if let Some(src) = dl.shader(fx.program) {
                        h.bytes(src.as_bytes());
                    }
                    if fx.custom >= 0 && (fx.custom as usize) < dl.customs().len() {
                        let ce = &dl.customs()[fx.custom as usize];
                        let b: Vec<u8> = ce.u.iter().flat_map(|f| f.to_bits().to_le_bytes()).collect();
                        h.bytes(&b);
                        for &t in &ce.tex {
                            h.u(t as u64);
                            h.u(texture_version(t) as u64);
                        }
                        h.u(ce.mesh_w as i64 as u64);
                        h.u(ce.mesh_h as i64 as u64);
                        if ce.vertex >= 0
                            && let Some(s) = dl.shader(ce.vertex)
                        {
                            h.bytes(s.as_bytes());
                        }
                        for &k in &ce.key {
                            let sp = if k.is_some() { dl.pass_of(k) } else { -1 };
                            if sp > 0 && (sp as usize) < key.len() {
                                h.u(key[sp as usize]);
                            }
                        }
                    }
                }
            }
            key[pi] = h.h;
        }
    }
}

/// What a backend keeps of a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CachedLayerSlot {
    pub id: LayerKey,
    pub key: u64,
    pub target: i32,
}

impl Default for CachedLayerSlot {
    fn default() -> CachedLayerSlot {
        CachedLayerSlot { id: LayerKey::NONE, key: 0, target: -1 }
    }
}

/// What names pass `pi` from frame to frame: its key, or (an unnamed one) its number with
/// the top bit set -- DIL's odd address, which no item's key is.
pub fn layer_identity(dl: &DrawList, pi: usize) -> LayerKey {
    let id = dl.passes()[pi].id;
    if id.is_some() { id } else { LayerKey((1u64 << 63) | pi as u64) }
}

/// A backend's layer target, as match_layers() hands it back to the pool.
pub trait HeldTarget {
    fn set_held(&mut self, held: bool);
}

/// Last frame's texture for each layer whose key has not changed.
pub fn match_layers<T: HeldTarget>(dl: &DrawList, key: &[u64], cache: &mut Vec<CachedLayerSlot>, targets: &mut [T], hit: &mut [bool], made: &mut [i32]) {
    let n = dl.passes().len();
    let mut next = vec![CachedLayerSlot::default(); n];
    let mut taken = vec![false; cache.len()];
    for pi in 1..n {
        let id = layer_identity(dl, pi);
        next[pi].id = id;
        let at = if pi < cache.len() && cache[pi].id == id && !taken[pi] { Some(pi) } else { (0..cache.len()).find(|&j| cache[j].id == id && !taken[j]) };
        let Some(at) = at else { continue };
        taken[at] = true;
        let o = cache[at];
        if o.target >= 0 && o.key == key[pi] {
            hit[pi] = true;
            made[pi] = o.target;
            next[pi].key = o.key;
            next[pi].target = o.target;
        } else if o.target >= 0 {
            targets[o.target as usize].set_held(false);
        }
    }
    for j in 0..cache.len() {
        if !taken[j] && cache[j].target >= 0 {
            targets[cache[j].target as usize].set_held(false);
        }
    }
    *cache = next;
}

/// [`match_layers`] over a frame's plan -- its keys in, `hit` and `made` out -- with the
/// plan's own scratch: nothing allocated.
pub fn match_layers_in<T: HeldTarget>(dl: &DrawList, plan: &mut LayerPlan, cache: &mut Vec<CachedLayerSlot>, targets: &mut [T]) {
    let n = dl.passes().len();
    let LayerPlan { key, hit, made, next, taken, .. } = plan;
    next.clear();
    next.resize(n, CachedLayerSlot::default());
    taken.clear();
    taken.resize(cache.len(), false);
    for pi in 1..n {
        let id = layer_identity(dl, pi);
        next[pi].id = id;
        let at = if pi < cache.len() && cache[pi].id == id && !taken[pi] { Some(pi) } else { (0..cache.len()).find(|&j| cache[j].id == id && !taken[j]) };
        let Some(at) = at else { continue };
        taken[at] = true;
        let o = cache[at];
        if o.target >= 0 && o.key == key[pi] {
            hit[pi] = true;
            made[pi] = o.target;
            next[pi].key = o.key;
            next[pi].target = o.target;
        } else if o.target >= 0 {
            targets[o.target as usize].set_held(false);
        }
    }
    for j in 0..cache.len() {
        if !taken[j] && cache[j].target >= 0 {
            targets[cache[j].target as usize].set_held(false);
        }
    }
    std::mem::swap(cache, next);
}

// ---- the colour under a point ----

#[derive(Clone, Copy, Default)]
struct Pm {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

fn pm_of(c: u32) -> Pm {
    Pm { r: (c & 0xFF) as f32 / 255.0, g: ((c >> 8) & 0xFF) as f32 / 255.0, b: ((c >> 16) & 0xFF) as f32 / 255.0, a: (c >> 24) as f32 / 255.0 }
}

fn over(dst: &mut Pm, src: &Pm) {
    let k = 1.0 - src.a;
    dst.r = src.r + dst.r * k;
    dst.g = src.g + dst.g * k;
    dst.b = src.b + dst.b * k;
    dst.a = src.a + dst.a * k;
}

fn triangle_at(p: Vec2, a: &DrawVert, b: &DrawVert, c: &DrawVert) -> Option<Pm> {
    let d = (b.pos.y - c.pos.y) * (a.pos.x - c.pos.x) + (c.pos.x - b.pos.x) * (a.pos.y - c.pos.y);
    if d.abs() < 1e-9 {
        return None;
    }
    let wa = ((b.pos.y - c.pos.y) * (p.x - c.pos.x) + (c.pos.x - b.pos.x) * (p.y - c.pos.y)) / d;
    let wb = ((c.pos.y - a.pos.y) * (p.x - c.pos.x) + (a.pos.x - c.pos.x) * (p.y - c.pos.y)) / d;
    let wc = 1.0 - wa - wb;
    if wa < 0.0 || wb < 0.0 || wc < 0.0 {
        return None;
    }
    let (ca, cb, cc) = (pm_of(a.col), pm_of(b.col), pm_of(c.col));
    Some(Pm { r: ca.r * wa + cb.r * wb + cc.r * wc, g: ca.g * wa + cb.g * wb + cc.g * wc, b: ca.b * wa + cb.b * wb + cc.b * wc, a: ca.a * wa + cb.a * wb + cc.a * wc })
}

fn drawn_back_flat(v: &DrawVert, b: &ClipRect) -> bool {
    let near = |x: f32, y: f32| (x - y).abs() < 0.5;
    (near(v.pos.x, b.x0) || near(v.pos.x, b.x1)) && (near(v.pos.y, b.y0) || near(v.pos.y, b.y1))
}

fn paint_at(dl: &DrawList, pass: i32, p: Vec2, depth: i32) -> Pm {
    let mut out = Pm::default();
    if depth > 8 {
        return out;
    }
    let passes = dl.passes();
    let vtx = dl.vertices();
    let idx = dl.indices();
    let ds = draw_shared();
    for c in dl.commands() {
        if c.pass != pass || c.elem_count == 0 {
            continue;
        }
        if p.x < c.clip.x0 || p.x >= c.clip.x1 || p.y < c.clip.y0 || p.y >= c.clip.y1 {
            continue;
        }
        if c.variant != Variant::None || c.blend != BlendMode::Normal || c.stencil != StencilMode::None {
            continue;
        }
        // the solid fills as items (`soft`): plain rectangles, and the inside of a rounded
        // one in one colour (its corners and its border passed over)
        if cfg!(feature = "soft") && c.kind != ItemKind::Mesh {
            let (from, to) = (c.idx_offset as usize, (c.idx_offset + c.elem_count) as usize);
            if c.kind == ItemKind::Rects && c.tex == ds.white_tex {
                for r in dl.item_rects()[from..to].iter().filter(|r| p.x >= r.x0 && p.x < r.x1 && p.y >= r.y0 && p.y < r.y1) {
                    over(&mut out, &pm_of(r.col));
                }
            } else if c.kind == ItemKind::Shapes {
                for s in dl.item_shapes()[from..to].iter().filter(|s| s.kind == ShapeKind::RoundRect && s.brush < 0) {
                    let inn = s.border + s.r[0].max(s.r[1]).max(s.r[2]).max(s.r[3]);
                    if p.x >= s.x0 + inn && p.x < s.x1 - inn && p.y >= s.y0 + inn && p.y < s.y1 - inn {
                        over(&mut out, &pm_of(s.col));
                    }
                }
            }
            continue;
        }
        let layer = c.tex_pass > 0 && (c.tex_pass as usize) < passes.len();
        if layer && (c.effect.kind != EffectKind::None || passes[c.tex_pass as usize].tex_w > 0) {
            continue;
        }
        if !layer && (c.tex_pass >= 0 || c.tex != ds.white_tex) {
            continue;
        }
        let mut k = c.idx_offset;
        while k + 2 < c.idx_offset + c.elem_count {
            let (a, b, d) = (&vtx[idx[k as usize] as usize], &vtx[idx[k as usize + 1] as usize], &vtx[idx[k as usize + 2] as usize]);
            k += 3;
            if layer {
                let bx = &passes[c.tex_pass as usize].box_;
                if !drawn_back_flat(a, bx) || !drawn_back_flat(b, bx) || !drawn_back_flat(d, bx) {
                    continue;
                }
            } else {
                let w = ds.white_uv;
                if a.uv.x != w.x || a.uv.y != w.y || b.uv.x != w.x || b.uv.y != w.y || d.uv.x != w.x || d.uv.y != w.y {
                    continue;
                }
            }
            let Some(here) = triangle_at(p, a, b, d) else {
                continue;
            };
            if layer {
                let mut inn = paint_at(dl, c.tex_pass, p, depth + 1);
                inn = Pm { r: inn.r * here.r, g: inn.g * here.g, b: inn.b * here.b, a: inn.a * here.a };
                over(&mut out, &inn);
            } else {
                over(&mut out, &here);
            }
        }
    }
    out
}

/// What the screen's pass paints at `p` over `under` (opaque): from the solid fills alone.
pub fn solid_color_at(dl: &DrawList, p: Vec2, under: u32) -> u32 {
    let p = Vec2::new(p.x + 0.0137, p.y + 0.0291);
    let mut out = pm_of(under | 0xFF00_0000);
    over(&mut out, &paint_at(dl, 0, p, 0));
    let byte = |v: f32| {
        f2u(if v <= 0.0 {
            0.0
        } else if v >= 1.0 {
            255.0
        } else {
            v * 255.0 + 0.5
        })
    };
    byte(out.r) | (byte(out.g) << 8) | (byte(out.b) << 16) | 0xFF00_0000
}
