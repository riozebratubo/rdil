//! The draw list of a build with the `soft` feature: items in place of triangles (DIL's
//! dil_draw_items.inc; see "Items" in draw/mod.rs).
//!
//! Every function here is the one list.rs compiles without the feature, asked the same
//! thing: where that one writes a mesh, this one writes down what was asked for, in device
//! pixels, and gpu/soft.rs draws it. What stays a mesh is what is written a vertex at a
//! time (prim_vtx), which both builds share: a layer drawn back, a box shadow's quad, a
//! perspective grid.

use super::*;

/// A straight colour as an item holds it: premultiplied, faded by `alpha`.
#[inline]
fn item_col(col: u32, alpha: f32, flat: bool) -> u32 {
    let mut a = (col >> 24) & 0xFF;
    if !flat {
        a = f2u(a as f32 * alpha + 0.5);
    }
    premul_a(col, a)
}

#[inline]
fn numbers(v: f32) -> bool {
    v * 0.0 == 0.0
}

/// Where the runs of `k` began when the recording did.
fn mark_of(m: &RecordMark, k: ItemKind) -> usize {
    match k {
        ItemKind::Rects => m.rects,
        ItemKind::Quads => m.quads,
        ItemKind::Shapes => m.shapes,
        ItemKind::Mesh => m.idx,
    }
}

impl DrawList {
    // ---- commands ----

    fn run_size(&self, k: ItemKind) -> usize {
        match k {
            ItemKind::Rects => self.rects.len(),
            ItemKind::Quads => self.quads.len(),
            ItemKind::Shapes => self.shapes.len(),
            ItemKind::Mesh => self.idx.len(),
        }
    }

    /// A primitive of vertices: noted, and made by the first vertex or index written
    /// (mesh_open()). Text and pictures bracket every quad as a primitive of vertices and
    /// then write none, and a command made for each would end the run of quads before it.
    pub(super) fn open_cmd(&mut self) {
        self.open_vtx = self.vtx.len();
        self.open_idx = self.idx.len();
        self.open = true;
        self.bad = 0.0;
        self.mesh_pending = true;
    }

    pub(super) fn mesh_open(&mut self) {
        self.mesh_pending = false;
        self.open_run(ItemKind::Mesh);
    }

    /// Makes sure the last command is a run of `k` with the clip, texture and state in
    /// force, starting one if it is not: what open_cmd() is without the feature.
    fn open_run(&mut self, k: ItemKind) {
        let c = self.clip_stack.last().copied().unwrap_or_default();
        let t = self.tex_stack.last().copied().unwrap_or(0);
        let p = self.pass_stack.last().copied().unwrap_or(0);
        let at = self.run_size(k) as u32;
        let fresh = DrawCmd { clip: c, tex: t, pass: p, variant: self.cur_variant, vparams: self.cur_vparams, sampler: self.cur_sampler, blend: self.cur_blend, stencil: self.cur_stencil, kind: k, idx_offset: at, ..DrawCmd::default() };
        if self.cmds.is_empty() || self.sealed {
            self.sealed = false;
            self.cmds.push(fresh);
            return;
        }
        let n_idx = self.idx.len() as u32;
        let b = self.cmds.last_mut().expect("a command");
        // a mesh being written counts its indices only when it is closed
        if b.kind == ItemKind::Mesh {
            b.elem_count = n_idx.wrapping_sub(b.idx_offset);
        }
        if b.elem_count == 0 && b.tex_pass < 0 {
            let (effect, tex1) = (b.effect, b.tex1);
            *b = fresh;
            b.effect = effect;
            b.tex1 = tex1;
            return;
        }
        if b.kind == k && b.uvmap == -1 && b.tex_pass < 0 && !b.effect.any() && same_clip(&b.clip, &c) && b.tex == t && b.pass == p && b.variant == fresh.variant && b.vparams == fresh.vparams && b.sampler == fresh.sampler && b.blend == fresh.blend && b.stencil == fresh.stencil {
            return;
        }
        self.cmds.push(fresh);
    }

    /// Counts what the primitive wrote; one with a vertex not a number is left out whole.
    pub(super) fn close_cmd(&mut self) {
        if self.open && !(self.bad == 0.0) && self.open_vtx <= self.vtx.len() && self.open_idx <= self.idx.len() {
            self.vtx.truncate(self.open_vtx);
            self.idx.truncate(self.open_idx);
        }
        self.open = false;
        self.bad = 0.0;
        self.mesh_pending = false;
        self.count_run();
    }

    fn count_run(&mut self) {
        let Some(k) = self.cmds.last().map(|b| b.kind) else { return };
        let n = self.run_size(k) as u32;
        let b = self.cmds.last_mut().expect("a command");
        b.elem_count = n.saturating_sub(b.idx_offset);
    }

    /// What an item writer ends with: the run counts it, and a primitive of vertices open
    /// around it starts a mesh of its own if it writes one after.
    fn item_done(&mut self) {
        self.count_run();
        self.mesh_pending = self.open;
    }

    /// Nothing to make room for: an item is not vertices.
    pub fn prim_reserve(&mut self, _idx_count: usize, _vtx_count: usize) {}

    // ---- rectangles, glyphs and pictures ----

    /// The corners of an upright box through the transform in force, when that moves it
    /// and scales it evenly the right way up (a corner's arc stays an arc), and the scale.
    fn device_box(&self, a: Vec2, b: Vec2) -> Option<(f32, f32, f32, f32, f32)> {
        if self.xf_flat {
            return Some((a.x, a.y, b.x, b.y, 1.0));
        }
        let x = &self.xf;
        if x.b != 0.0 || x.c != 0.0 || x.a != x.d || !(x.a > 0.0) {
            return None;
        }
        Some((a.x * x.a + x.tx, a.y * x.d + x.ty, b.x * x.a + x.tx, b.y * x.d + x.ty, x.a))
    }

    pub fn add_rect_filled(&mut self, a: Vec2, b: Vec2, col: u32, r: Corners, flush: Flush) {
        if invisible(col) || b.x <= a.x || b.y <= a.y {
            return;
        }
        let pc = item_col(col, self.alpha, self.alpha_flat);
        if pc == 0 {
            return;
        }
        if !r.any() && self.xf.keeps_rects() {
            // hard edges, and a thin one on whole pixels: as list.rs's, to the same corners
            let (mut d0, mut d1) = if self.xf_flat { (a, b) } else { (self.xf.map(a), self.xf.map(b)) };
            let swapped = !self.xf_flat && self.xf.a == 0.0 && self.xf.d == 0.0;
            let (mut kx, mut ky) = if swapped { (flush.y as i32, flush.x as i32) } else { (flush.x as i32, flush.y as i32) };
            if d0.x > d1.x {
                std::mem::swap(&mut d0.x, &mut d1.x);
                kx = -kx;
            }
            if d0.y > d1.y {
                std::mem::swap(&mut d0.y, &mut d1.y);
                ky = -ky;
            }
            whole_rows(&mut d0.x, &mut d1.x, kx, false);
            whole_rows(&mut d0.y, &mut d1.y, ky, false);
            if !numbers(d0.x + d0.y + d1.x + d1.y) {
                return;
            }
            self.open_run(ItemKind::Rects);
            self.rects.push(ItemRect { x0: d0.x, y0: d0.y, x1: d1.x, y1: d1.y, col: pc });
            self.item_done();
            return;
        }
        if let Some((x0, y0, x1, y1, k)) = self.device_box(a, b)
            && numbers(x0 + y0 + x1 + y1)
        {
            let f = fit_corners(b.x - a.x, b.y - a.y, r);
            self.open_run(ItemKind::Shapes);
            self.shapes.push(ItemShape { kind: ShapeKind::RoundRect, col: pc, x0, y0, x1, y1, r: [f.tl * k, f.tr * k, f.br * k, f.bl * k], ..ItemShape::default() });
            self.item_done();
            return;
        }
        self.path_rect(a, b, r);
        self.path_fill_convex(col);
    }

    /// A rectangle and its border (Rectangle); false, drawing nothing, for a border under
    /// one fringe wide, or a box turned or stretched unevenly: the caller fills and strokes.
    pub fn add_rect_bordered(&mut self, a: Vec2, b: Vec2, r: Corners, bw: f32, fill: u32, col: u32) -> bool {
        if b.x <= a.x || b.y <= a.y {
            return true;
        }
        let aa = self.aa_size();
        if !(bw >= aa) {
            return false;
        }
        if invisible(col) {
            self.add_rect_filled(a, b, fill, r, Flush::default());
            return true;
        }
        let (w, h) = (b.x - a.x, b.y - a.y);
        if bw * 2.0 >= w || bw * 2.0 >= h {
            self.add_rect_filled(a, b, col, r, Flush::default());
            return true;
        }
        let Some((x0, y0, x1, y1, k)) = self.device_box(a, b) else { return false };
        if !numbers(x0 + y0 + x1 + y1 + bw) {
            return true;
        }
        let f = fit_corners(w, h, r);
        let s = ItemShape {
            kind: ShapeKind::RoundRect,
            col: if invisible(fill) { 0 } else { item_col(fill, self.alpha, self.alpha_flat) },
            x0,
            y0,
            x1,
            y1,
            r: [f.tl * k, f.tr * k, f.br * k, f.bl * k],
            border: bw * k,
            border_col: item_col(col, self.alpha, self.alpha_flat),
            ..ItemShape::default()
        };
        if s.col == 0 && s.border_col == 0 {
            return true;
        }
        self.open_run(ItemKind::Shapes);
        self.shapes.push(s);
        self.item_done();
        true
    }

    pub fn prim_rect_uv(&mut self, a: Vec2, b: Vec2, mut uv_a: Vec2, mut uv_b: Vec2, col: u32) {
        if self.xf_flat || (self.xf.b == 0.0 && self.xf.c == 0.0) {
            let (mut d0, mut d1) = if self.xf_flat { (a, b) } else { (self.xf.map(a), self.xf.map(b)) };
            if d0.x > d1.x {
                std::mem::swap(&mut d0.x, &mut d1.x);
                std::mem::swap(&mut uv_a.x, &mut uv_b.x);
            }
            if d0.y > d1.y {
                std::mem::swap(&mut d0.y, &mut d1.y);
                std::mem::swap(&mut uv_a.y, &mut uv_b.y);
            }
            let pc = item_col(col, self.alpha, self.alpha_flat);
            if pc == 0 || !(d1.x > d0.x) || !(d1.y > d0.y) || !numbers(d0.x + d0.y + d1.x + d1.y + uv_a.x + uv_a.y + uv_b.x + uv_b.y) {
                return;
            }
            self.open_run(ItemKind::Quads);
            self.quads.push(ItemQuad { x0: d0.x, y0: d0.y, x1: d1.x, y1: d1.y, u0: uv_a.x, v0: uv_a.y, u1: uv_b.x, v1: uv_b.y, col: pc });
            self.item_done();
            return;
        }
        // turned: two triangles, as without the feature
        let i = self.vtx_index();
        self.prim_vtx(Vec2::new(a.x, a.y), Vec2::new(uv_a.x, uv_a.y), col);
        self.prim_vtx(Vec2::new(b.x, a.y), Vec2::new(uv_b.x, uv_a.y), col);
        self.prim_vtx(Vec2::new(b.x, b.y), Vec2::new(uv_b.x, uv_b.y), col);
        self.prim_vtx(Vec2::new(a.x, b.y), Vec2::new(uv_a.x, uv_b.y), col);
        self.idx.extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
    }

    // ---- shapes ----

    /// A brush for `g` along from..to, in the coordinates being drawn in; None when there
    /// is no room, or the map is not numbers.
    fn add_brush(&mut self, g: &Gradient, from: Vec2, to: Vec2) -> Option<i16> {
        if !g.any() || self.brushes.len() >= 32767 {
            return None;
        }
        // along the axis in the coordinates being drawn in, then through the transform in
        // force undone, so the renderer reads it from a device pixel: exact under a skew
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let len2 = dx * dx + dy * dy;
        let (mut gx, mut gy, mut g0) = (0.0f32, 0.0f32, 0.0f32);
        if len2 > 0.0 {
            gx = dx / len2;
            gy = dy / len2;
            g0 = -(from.x * dx + from.y * dy) / len2;
        }
        let mut br = ItemBrush::default();
        if self.xf_flat {
            br.tx = gx;
            br.ty = gy;
            br.t0 = g0;
        } else {
            let inv = self.xf.invert()?;
            br.tx = gx * inv.a + gy * inv.b;
            br.ty = gx * inv.c + gy * inv.d;
            br.t0 = gx * inv.tx + gy * inv.ty + g0;
        }
        if !numbers(br.tx + br.ty + br.t0) {
            return None;
        }
        br.first = self.stops.len() as u32;
        br.count = g.count() as u32;
        for s in g.stops {
            let mut c = pm(s.col);
            if !self.alpha_flat {
                c = scale_pm(c, self.alpha);
            }
            self.stops.push(GradientStop { at: s.at, col: c });
        }
        self.brushes.push(br);
        Some((self.brushes.len() - 1) as i16)
    }

    /// The outline `pts` as a Poly shape, in `col` (premultiplied) or `brush`.
    fn add_poly_shape(&mut self, pts: &[Vec2], col: u32, brush: i16, even_odd: bool) {
        let n = pts.len();
        if n < 3 || (col == 0 && brush < 0) {
            return;
        }
        let mut s = ItemShape { kind: ShapeKind::Poly, even_odd, col, brush, first: self.points.len() as u32, count: n as u32, ..ItemShape::default() };
        let mut sum = 0.0f32;
        for (i, &q) in pts.iter().enumerate() {
            let p = if self.xf_flat { q } else { self.xf.map(q) };
            sum += p.x + p.y;
            if i == 0 {
                s.x0 = p.x;
                s.x1 = p.x;
                s.y0 = p.y;
                s.y1 = p.y;
            } else {
                s.x0 = if p.x < s.x0 { p.x } else { s.x0 };
                s.y0 = if p.y < s.y0 { p.y } else { s.y0 };
                s.x1 = if p.x > s.x1 { p.x } else { s.x1 };
                s.y1 = if p.y > s.y1 { p.y } else { s.y1 };
            }
            self.points.push(p);
        }
        if !numbers(sum) {
            self.points.truncate(s.first as usize);
            return;
        }
        self.open_run(ItemKind::Shapes);
        self.shapes.push(s);
        self.item_done();
    }

    /// Closed outlines filled together, by a fill rule: one after another in `pts`, ring i
    /// `sizes[i]` points. What a path's fills and strokes are in this build. Each ring
    /// after the first is reached from the first's first point and left for it again, along
    /// one line there and back, so the seams count for nothing under either rule.
    pub fn add_path_fill(&mut self, pts: &[Vec2], sizes: &[usize], col: u32, even_odd: bool) {
        if sizes.is_empty() || invisible(col) {
            return;
        }
        let mut out = std::mem::take(&mut self.grad_scratch);
        out.clear();
        let mut at = 0usize;
        let mut home: Option<Vec2> = None;
        for &n in sizes {
            if n >= 3 && at + n <= pts.len() {
                out.extend_from_slice(&pts[at..at + n]);
                out.push(pts[at]);
                match home {
                    None => home = Some(pts[at]),
                    Some(h) => out.push(h),
                }
            }
            at += n;
        }
        let pc = item_col(col, self.alpha, self.alpha_flat);
        self.add_poly_shape(&out, pc, -1, even_odd);
        self.grad_scratch = out;
    }

    pub fn add_convex_poly_filled(&mut self, pts: &[Vec2], col: u32) {
        if pts.len() < 3 || invisible(col) {
            return;
        }
        let pc = item_col(col, self.alpha, self.alpha_flat);
        self.add_poly_shape(pts, pc, -1, false);
    }

    /// Each point coloured by where it falls along `g`'s axis.
    pub fn add_convex_poly_gradient(&mut self, pts: &[Vec2], g: &Gradient, from: Vec2, to: Vec2) {
        if pts.len() < 3 || !g.any() {
            return;
        }
        if let Some(brush) = self.add_brush(g, from, to) {
            self.add_poly_shape(pts, 0, brush, false);
        }
    }

    /// ...with the gradient run over the box `ga`..`gb`.
    pub fn add_rect_gradient_over(&mut self, a: Vec2, b: Vec2, g: &Gradient, r: Corners, ga: Vec2, gb: Vec2) {
        if !g.any() || b.x <= a.x || b.y <= a.y {
            return;
        }
        if g.count() == 1 {
            self.add_rect_filled(a, b, g.stops[0].col, r, Flush::default());
            return;
        }
        let rad = g.angle * (PI / 180.0);
        let dir = Vec2::new(rad.sin(), rad.cos());
        let mid = Vec2::new((ga.x + gb.x) * 0.5, (ga.y + gb.y) * 0.5);
        let half = dir.x.abs() * (gb.x - ga.x) * 0.5 + dir.y.abs() * (gb.y - ga.y) * 0.5;
        let from = Vec2::new(mid.x - dir.x * half, mid.y - dir.y * half);
        let to = Vec2::new(mid.x + dir.x * half, mid.y + dir.y * half);
        let Some(brush) = self.add_brush(g, from, to) else { return };
        if let Some((x0, y0, x1, y1, k)) = self.device_box(a, b)
            && numbers(x0 + y0 + x1 + y1)
        {
            let f = fit_corners(b.x - a.x, b.y - a.y, r);
            self.open_run(ItemKind::Shapes);
            self.shapes.push(ItemShape { kind: ShapeKind::RoundRect, brush, x0, y0, x1, y1, r: [f.tl * k, f.tr * k, f.br * k, f.bl * k], ..ItemShape::default() });
            self.item_done();
            return;
        }
        self.path_rect(a, b, r);
        let mut poly = std::mem::take(&mut self.grad_poly);
        std::mem::swap(&mut poly, &mut self.path);
        self.path.clear();
        self.add_poly_shape(&poly, 0, brush, false);
        self.grad_poly = poly;
    }

    /// A stroke as the outline of what it covers: a rail along each side of the line,
    /// joined at the ends (open) or as two rings with a seam between them (closed).
    pub fn add_polyline(&mut self, pts: &[Vec2], mut col: u32, closed: bool, mut thickness: f32) {
        let n = pts.len();
        if n < 2 || invisible(col) {
            return;
        }
        // thinner than a pixel is drawn a pixel wide and faded
        let aa = self.aa_size();
        if thickness < aa {
            let f = if thickness <= 0.0 { 0.0 } else { thickness / aa };
            let a = f2u(((col >> 24) & 0xFF) as f32 * f + 0.5);
            col = (col & 0x00FF_FFFF) | (a << 24);
            thickness = aa;
            if invisible(col) {
                return;
            }
        }
        let count = if closed { n } else { n - 1 };
        self.normals.resize(n, Vec2::default());
        for i0 in 0..count {
            let i1 = if i0 + 1 == n { 0 } else { i0 + 1 };
            let (mut nx, mut ny) = (pts[i1].y - pts[i0].y, -(pts[i1].x - pts[i0].x));
            normalize2(&mut nx, &mut ny);
            self.normals[i0] = Vec2::new(nx, ny);
        }
        if !closed {
            self.normals[n - 1] = self.normals[n - 2];
        }
        let half = thickness * 0.5;
        let mut left = std::mem::take(&mut self.grad_inner);
        let mut right = std::mem::take(&mut self.grad_outer);
        left.clear();
        right.clear();
        for i in 0..n {
            let i_prev = if closed {
                if i == 0 { n - 1 } else { i - 1 }
            } else if i == 0 {
                0
            } else {
                i - 1
            };
            let mut dx = (self.normals[i_prev].x + self.normals[i].x) * 0.5;
            let mut dy = (self.normals[i_prev].y + self.normals[i].y) * 0.5;
            fix_normal2(&mut dx, &mut dy);
            left.push(Vec2::new(pts[i].x + dx * half, pts[i].y + dy * half));
            right.push(Vec2::new(pts[i].x - dx * half, pts[i].y - dy * half));
        }
        let mut out = std::mem::take(&mut self.grad_band);
        out.clear();
        out.extend_from_slice(&left);
        if closed {
            out.push(left[0]);
            out.push(right[0]);
            for i in (1..n).rev() {
                out.push(right[i]);
            }
            out.push(right[0]);
        } else {
            for i in (0..n).rev() {
                out.push(right[i]);
            }
        }
        let pc = item_col(col, self.alpha, self.alpha_flat);
        self.add_poly_shape(&out, pc, -1, false);
        self.grad_inner = left;
        self.grad_outer = right;
        self.grad_band = out;
    }

    // ---- recordings ----

    pub fn record_begin(&mut self) -> RecordMark {
        self.close_cmd();
        let m = RecordMark {
            vtx: self.vtx.len(),
            idx: self.idx.len(),
            cmds: self.cmds.len(),
            passes: self.passes.len(),
            shaders: self.shaders.len(),
            vparams: self.vparams.len(),
            customs: self.customs.len(),
            last: *self.cmds.last().expect("a command"),
            sealed: self.sealed,
            rects: self.rects.len(),
            quads: self.quads.len(),
            shapes: self.shapes.len(),
            points: self.points.len(),
            brushes: self.brushes.len(),
            stops: self.stops.len(),
            uvmaps: self.uvmaps.len(),
        };
        self.clip_stack.push(ClipRect::new(-OPEN, -OPEN, OPEN, OPEN));
        m
    }

    pub fn record_end(&mut self, m: &RecordMark, origin: Vec2, out: &mut DrawRecording) -> bool {
        self.pop_clip();
        self.close_cmd();
        let mut ok = self.passes.len() == m.passes && self.shaders.len() == m.shaders && self.customs.len() == m.customs;
        fn clear(out: &mut DrawRecording) {
            out.vtx.clear();
            out.idx.clear();
            out.runs.clear();
            out.vps.clear();
            out.rects.clear();
            out.quads.clear();
            out.shapes.clear();
            out.points.clear();
            out.brushes.clear();
            out.stops.clear();
        }
        clear(out);
        let (ox, oy) = (origin.x, origin.y);
        if ok {
            let mut k = m.cmds - 1;
            while k < self.cmds.len() && ok {
                let d = self.cmds[k];
                k += 1;
                let mk = mark_of(m, d.kind);
                let from = (d.idx_offset as usize).max(mk);
                let to = d.idx_offset as usize + d.elem_count as usize;
                if to <= from {
                    continue;
                }
                let kept_variant = d.variant != Variant::None && variant_replays(d.variant) && d.vparams >= 0 && (d.vparams as usize) < self.vparams.len() && out.vps.len() < 32767;
                if d.tex_pass >= 0 || d.effect.any() || d.pass != m.last.pass || d.uvmap != -1 || (d.variant != Variant::None && !kept_variant) {
                    ok = false;
                    break;
                }
                let own_clip = !open_clip(&d.clip);
                let mut r = Run {
                    own_clip,
                    clip: if own_clip { ClipRect::new(d.clip.x0 - ox, d.clip.y0 - oy, d.clip.x1 - ox, d.clip.y1 - oy) } else { ClipRect::default() },
                    tex: d.tex,
                    sampler: d.sampler,
                    blend: d.blend,
                    count: (to - from) as u32,
                    kind: d.kind,
                    ..Run::default()
                };
                if kept_variant {
                    r.variant = d.variant;
                    r.vp = out.vps.len() as i16;
                    out.vps.push(self.vparams[d.vparams as usize]);
                }
                out.runs.push(r);
                match d.kind {
                    ItemKind::Mesh => {
                        let first = m.vtx as DrawIdx;
                        let ins = &self.idx[from..to];
                        if ins.iter().any(|&i| i < first) {
                            ok = false; // shares a vertex written before
                            break;
                        }
                        out.idx.extend(ins.iter().map(|&i| i.wrapping_sub(first)));
                    }
                    ItemKind::Rects => out.rects.extend(self.rects[from..to].iter().map(|s| ItemRect { x0: s.x0 - ox, y0: s.y0 - oy, x1: s.x1 - ox, y1: s.y1 - oy, col: s.col })),
                    ItemKind::Quads => out.quads.extend(self.quads[from..to].iter().map(|q| ItemQuad { x0: q.x0 - ox, y0: q.y0 - oy, x1: q.x1 - ox, y1: q.y1 - oy, ..*q })),
                    ItemKind::Shapes => {
                        for i in from..to {
                            let mut s = self.shapes[i];
                            s.x0 -= ox;
                            s.y0 -= oy;
                            s.x1 -= ox;
                            s.y1 -= oy;
                            if s.kind == ShapeKind::Poly {
                                let p0 = s.first as usize;
                                s.first = out.points.len() as u32;
                                out.points.extend(self.points[p0..p0 + s.count as usize].iter().map(|p| Vec2::new(p.x - ox, p.y - oy)));
                            }
                            if s.brush >= 0 {
                                // where a pixel is along the axis, from the corner
                                let mut br = self.brushes[s.brush as usize];
                                br.t0 += br.tx * ox + br.ty * oy;
                                let s0 = br.first as usize;
                                br.first = out.stops.len() as u32;
                                out.stops.extend_from_slice(&self.stops[s0..s0 + br.count as usize]);
                                if out.brushes.len() >= 32767 {
                                    ok = false;
                                    break;
                                }
                                s.brush = out.brushes.len() as i16;
                                out.brushes.push(br);
                            }
                            out.shapes.push(s);
                        }
                    }
                }
            }
        }
        if ok {
            out.vtx.extend(self.vtx[m.vtx..].iter().map(|v| DrawVert { pos: Vec2::new(v.pos.x + -ox, v.pos.y + -oy), uv: v.uv, col: v.col }));
        } else {
            clear(out);
        }
        // as it was before the recording began
        self.vtx.truncate(m.vtx);
        self.idx.truncate(m.idx);
        self.rects.truncate(m.rects);
        self.quads.truncate(m.quads);
        self.shapes.truncate(m.shapes);
        self.points.truncate(m.points);
        self.brushes.truncate(m.brushes);
        self.stops.truncate(m.stops);
        self.uvmaps.truncate(m.uvmaps);
        self.cmds.truncate(m.cmds);
        *self.cmds.last_mut().expect("a command") = m.last;
        self.passes.truncate(m.passes);
        self.shaders.truncate(m.shaders);
        self.vparams.truncate(m.vparams);
        self.customs.truncate(m.customs);
        self.sealed = m.sealed;
        ok
    }

    /// Nothing kept, at no copy: what was painted stays, under the clip in force.
    pub fn record_drop(&mut self, m: &RecordMark) {
        self.pop_clip();
        self.close_cmd();
        let around = self.clip();
        let mut k = m.cmds - 1;
        while k < self.cmds.len() {
            if self.cmds[k].pass != m.last.pass {
                k += 1;
                continue;
            }
            let mk = mark_of(m, self.cmds[k].kind) as u32;
            if k + 1 == m.cmds && self.cmds[k].idx_offset < mk {
                // the command open before the recording: what it held then keeps its clip,
                // and what the recording joined to it is cut off into a command of its own
                let end = self.cmds[k].idx_offset + self.cmds[k].elem_count;
                if end <= mk {
                    k += 1;
                    continue;
                }
                let was = self.cmds[k].clip;
                if was.x0.max(around.x0) == was.x0 && was.y0.max(around.y0) == was.y0 && was.x1.min(around.x1) == was.x1 && was.y1.min(around.y1) == was.y1 {
                    k += 1;
                    continue;
                }
                let mut tail = self.cmds[k];
                tail.idx_offset = mk;
                tail.elem_count = end - mk;
                self.cmds[k].elem_count = mk - self.cmds[k].idx_offset;
                self.cmds.insert(k + 1, tail);
                k += 1;
            }
            let d = &mut self.cmds[k];
            let c = ClipRect::new(d.clip.x0.max(around.x0), d.clip.y0.max(around.y0), d.clip.x1.min(around.x1), d.clip.y1.min(around.y1));
            d.clip = if c.empty() { ClipRect::default() } else { c };
            k += 1;
        }
    }

    pub fn replay(&mut self, r: &DrawRecording, origin: Vec2) {
        if r.runs.is_empty() {
            return;
        }
        let base = self.vtx.len() as DrawIdx;
        self.vtx.extend(r.vtx.iter().map(|v| DrawVert { pos: Vec2::new(v.pos.x + origin.x, v.pos.y + origin.y), uv: v.uv, col: v.col }));
        let (ox, oy) = (origin.x, origin.y);
        let around = self.clip();
        let (mut at_idx, mut at_rect, mut at_quad, mut at_shape) = (0usize, 0usize, 0usize, 0usize);
        let touch = draw_shared().touch_texture;
        let mut touched: TextureId = 0;
        for run in &r.runs {
            if let Some(t) = touch
                && run.tex != touched
            {
                t(run.tex);
                touched = run.tex;
            }
            let n = run.count as usize;
            let mut c = around;
            if run.own_clip {
                c.x0 = c.x0.max(run.clip.x0 + ox);
                c.y0 = c.y0.max(run.clip.y0 + oy);
                c.x1 = c.x1.min(run.clip.x1 + ox);
                c.y1 = c.y1.min(run.clip.y1 + oy);
            }
            if !c.empty() {
                self.clip_stack.push(c);
                self.tex_stack.push(run.tex);
                let (was, was_blend) = (self.cur_sampler, self.cur_blend);
                self.cur_sampler = run.sampler;
                self.cur_blend = run.blend;
                let (was_variant, was_vparams) = (self.cur_variant, self.cur_vparams);
                if run.variant != Variant::None {
                    let vp = r.vps[run.vp as usize];
                    self.set_variant(run.variant, Some(&vp));
                }
                self.open_run(run.kind);
                match run.kind {
                    ItemKind::Mesh => self.idx.extend(r.idx[at_idx..at_idx + n].iter().map(|&i| i.wrapping_add(base))),
                    ItemKind::Rects => self.rects.extend(r.rects[at_rect..at_rect + n].iter().map(|s| ItemRect { x0: s.x0 + ox, y0: s.y0 + oy, x1: s.x1 + ox, y1: s.y1 + oy, col: s.col })),
                    ItemKind::Quads => self.quads.extend(r.quads[at_quad..at_quad + n].iter().map(|q| ItemQuad { x0: q.x0 + ox, y0: q.y0 + oy, x1: q.x1 + ox, y1: q.y1 + oy, ..*q })),
                    ItemKind::Shapes => {
                        for i in 0..n {
                            let mut s = r.shapes[at_shape + i];
                            s.x0 += ox;
                            s.y0 += oy;
                            s.x1 += ox;
                            s.y1 += oy;
                            if s.brush >= 0 {
                                if self.brushes.len() >= 32767 {
                                    continue;
                                }
                                let mut br = r.brushes[s.brush as usize];
                                br.t0 -= br.tx * ox + br.ty * oy;
                                let s0 = br.first as usize;
                                br.first = self.stops.len() as u32;
                                self.stops.extend_from_slice(&r.stops[s0..s0 + br.count as usize]);
                                s.brush = self.brushes.len() as i16;
                                self.brushes.push(br);
                            }
                            if s.kind == ShapeKind::Poly {
                                let p0 = s.first as usize;
                                s.first = self.points.len() as u32;
                                self.points.extend(r.points[p0..p0 + s.count as usize].iter().map(|p| Vec2::new(p.x + ox, p.y + oy)));
                            }
                            self.shapes.push(s);
                        }
                    }
                }
                self.count_run();
                self.cur_variant = was_variant;
                self.cur_vparams = was_vparams;
                self.cur_sampler = was;
                self.cur_blend = was_blend;
                self.tex_stack.pop();
                self.clip_stack.pop();
            }
            match run.kind {
                ItemKind::Mesh => at_idx += n,
                ItemKind::Rects => at_rect += n,
                ItemKind::Quads => at_quad += n,
                ItemKind::Shapes => at_shape += n,
            }
        }
    }

    /// Fast frames move a recording in the list by rewriting its vertices, and an item is
    /// not vertices: this build takes every frame as a full one, so a recording drawn
    /// "fixed" is only drawn, and there is nothing to move afterwards.
    pub fn replay_fixed(&mut self, r: &DrawRecording, origin: Vec2) -> ReplaySpan {
        let s = ReplaySpan { around: self.clip(), v0: self.vtx.len(), c0: self.cmds.len(), ncmd: 0 };
        self.replay(r, origin);
        s
    }

    pub fn move_replayed(&mut self, _r: &DrawRecording, _s: &ReplaySpan, _origin: Vec2) {}
}
