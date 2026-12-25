//! rdil's side of the draw-list parity check (tools/draw-parity/run.ps1): the same scripts
//! through rdil-render's DrawList, the same line a script as draw_run.cpp prints with DIL's.

use rdil_render::draw::*;
use rdil_render::path::*;
use std::io::{BufRead, Write};

#[path = "draw_run_parts/font_ops.rs"]
mod font_ops;

/// The scripts' ShaderEffect sources: g0..g2 fragment stages, g3 a vertex stage.
const SHADER_TEXT: [&str; 4] = [
    "void main() { fColor = texture(source, dil_TexCoord0).bgra; }",
    "void main() { lowp vec4 c = texture(source, dil_TexCoord0); fColor = vec4(c.rgb * (0.5 + u0 * 0.01), c.a) * dil_Opacity; }",
    "void main() { fColor = texture(source, dil_TexCoord0 + vec2(u1, u2) * 0.001) * 0.75 + texture(uTex1, dil_TexCoord0) * 0.25; }",
    "void main() { dil_TexCoord0 = dil_MultiTexCoord0; gl_Position = dil_Matrix * (dil_Vertex + vec4(u3, 0.0, 0.0, 0.0)); }",
];

/// The Direct3D mode (run.ps1 -D3d): rdil's `d3d11` backend on the software rasteriser,
/// with hidden windows for the swap chains. draw_run.cpp says the same with DIL's.
#[cfg(feature = "d3d11")]
mod d3d_mode {
    use super::{Hash, SHADER_TEXT};
    use rdil_render::draw::{ClipRect, DrawList};
    use rdil_render::gpu::d3d11 as d;
    use rdil_sys::wgl::HiddenWindow;

    pub struct Windows {
        pub main: d::WindowId,
        pub second: Option<d::WindowId>,
        pub third: Option<d::WindowId>,
        _hidden: Vec<HiddenWindow>,
    }

    pub fn start() -> Option<Windows> {
        #[cfg(feature = "gl")]
        rdil_render::gpu::select(rdil_render::gpu::Api::D3d11);
        d::register_shader(SHADER_TEXT[0], include_bytes!("../../../tools/draw-parity/d3d/g0.cso"));
        d::register_shader(SHADER_TEXT[1], include_bytes!("../../../tools/draw-parity/d3d/g1.cso"));
        d::register_shader(SHADER_TEXT[2], include_bytes!("../../../tools/draw-parity/d3d/g2.cso"));
        d::register_shader(SHADER_TEXT[3], include_bytes!("../../../tools/draw-parity/d3d/g3.cso"));
        let mut hidden = Vec::new();
        let mut window = |w, h, see_through| {
            let hw = HiddenWindow::new(w, h, see_through)?;
            let handle = d::Hwnd(hw.handle());
            hidden.push(hw);
            Some(handle)
        };
        let (main, _info) = d::create_main(window(640, 480, false)?, 640, 480, true, false)?;
        let second = window(200, 150, false).and_then(|h| d::create_secondary(h, 200, 150, false));
        let third = window(200, 150, true).and_then(|h| d::create_secondary(h, 200, 150, true));
        Some(Windows { main, second, third, _hidden: hidden })
    }

    /// One frame into a window: begun, drawn, read back, shown.
    pub fn window_frame(g: &mut Hash, t: Option<d::WindowId>, dl: &DrawList, w: i32, h: i32, keep: bool, dirty: Option<&ClipRect>) {
        g.i(t.is_some() as i32);
        let Some(t) = t else { return };
        g.i(d::buffer_age(t));
        g.i(d::begin(t, w, h, 0.1, 0.2, 0.3, keep) as i32);
        rdil_render::gpu::render(dl, w, h);
        // (a read that fails leaves what the last one read, as DIL's leaves its vector)
        let mut rgb = Vec::new();
        for (x, y, rw, rh) in [(0, 0, w, h), (10, 20, w - 30, h - 40)] {
            let got = d::read(t, x, y, rw, rh);
            g.i(got.is_some() as i32);
            if let Some(got) = got {
                rgb = got;
            }
            g.bytes(&rgb);
        }
        g.i(d::present(t, dirty) as i32);
    }
}

struct Hash {
    h: u64,
    n: u64,
    /// DRAW_DETAIL: R's values as they go in
    trace: bool,
}

impl Hash {
    fn new() -> Hash {
        Hash { h: 1469598103934665603, n: 0, trace: false }
    }
    fn bytes(&mut self, b: &[u8]) {
        for &c in b {
            self.h ^= c as u64;
            self.h = self.h.wrapping_mul(1099511628211);
        }
        self.n += b.len() as u64;
    }
    fn u32(&mut self, v: u32) {
        if self.trace {
            eprintln!("r {v:08x}");
        }
        self.bytes(&v.to_le_bytes());
    }
    fn i(&mut self, v: i32) {
        self.u32(v as u32);
    }
    fn u64(&mut self, v: u64) {
        self.u32(v as u32);
        self.u32((v >> 32) as u32);
    }
    /// A NaN as one NaN (draw_run.cpp says why).
    fn f(&mut self, v: f32) {
        self.u32(if v.is_nan() { 0x7FC0_0000 } else { v.to_bits() });
    }
    fn rect(&mut self, r: &ClipRect) {
        self.f(r.x0);
        self.f(r.y0);
        self.f(r.x1);
        self.f(r.y1);
    }
    fn text(&self, tag: &str) -> String {
        format!(" {tag} {}:{:016x}", self.n, self.h)
    }
}

/// The grid a projection draws a layer back through: as draw_run.cpp's grid3.
fn grid3(dl: &mut DrawList, m: &Mat3, b: ClipRect, tint: u32) {
    let n = 3;
    let base = dl.vtx_index();
    for j in 0..=n {
        for i in 0..=n {
            let (u, v) = (i as f32 / n as f32, j as f32 / n as f32);
            dl.prim_vtx(m.map(Vec2::new(b.x0 + (b.x1 - b.x0) * u, b.y0 + (b.y1 - b.y0) * v)), Vec2::new(u, v), tint);
        }
    }
    for j in 0..n {
        for i in 0..n {
            let a = base + (j * (n + 1) + i) as DrawIdx;
            let n2 = n as DrawIdx;
            for x in [a, a + 1, a + n2 + 2, a, a + n2 + 2, a + n2 + 1] {
                dl.prim_idx(x);
            }
        }
    }
}

struct Run {
    dl: DrawList,
    layers: Vec<i32>,
    marks: Vec<RecordMark>,
    recs: Vec<DrawRecording>,
    spans: Vec<ReplaySpan>,
    dt: DamageTracker,
    path: Path,
    gstops: Vec<GradientStop>,
    #[allow(clippy::type_complexity)]
    gopen: Option<(rdil_render::gradient::GradientKind, Vec2, Vec2, Vec2, f32, Vec2, f32, Vec2, f32, bool, DrawIdx)>,
    fo: font_ops::FontRun,
    v: Hash,
    i: Hash,
    c: Hash,
    p: Hash,
    r: Hash,
}

struct Args<'a> {
    it: std::str::SplitWhitespace<'a>,
    /// the whole line, for an op that takes the rest of it as text
    line: &'a str,
}

impl Args<'_> {
    fn f(&mut self) -> f32 {
        // "nan" as the UCRT's strtof reads it: every mantissa bit set (Rust's is 0x7FC00000),
        // so a NaN's payload runs through both the same
        match self.it.next() {
            Some("nan") => f32::from_bits(0x7FFF_FFFF),
            s => s.and_then(|s| s.parse().ok()).unwrap_or(0.0),
        }
    }
    fn n(&mut self) -> i64 {
        self.it.next().and_then(|s| s.parse().ok()).unwrap_or(0)
    }
    fn s(&mut self) -> String {
        self.it.next().unwrap_or("").to_string()
    }
    fn v2(&mut self) -> Vec2 {
        let x = self.f();
        Vec2::new(x, self.f())
    }
    fn rect(&mut self) -> ClipRect {
        ClipRect::new(self.f(), self.f(), self.f(), self.f())
    }
    fn corners(&mut self) -> Corners {
        Corners::new(self.f(), self.f(), self.f(), self.f())
    }
    fn mat(&mut self) -> Mat2D {
        Mat2D { a: self.f(), b: self.f(), c: self.f(), d: self.f(), tx: self.f(), ty: self.f() }
    }
    fn vp(&mut self) -> VariantParams {
        let mut p = VariantParams::default();
        for x in p.p.iter_mut() {
            *x = self.f();
        }
        p
    }
    fn stops(&mut self) -> Vec<GradientStop> {
        let k = self.n();
        (0..k).map(|_| GradientStop { at: self.f(), col: self.n() as u32 }).collect()
    }
    fn pts(&mut self) -> Vec<Vec2> {
        let k = self.n();
        (0..k).map(|_| self.v2()).collect()
    }
}

fn variant(n: i64) -> Variant {
    use Variant::*;
    [None, Gradient, RoundClip, BlendShader, ColorMatrix, OpacityMask, InnerShadow, Pattern, BoxShadow, SdfText, LcdText].get(n as usize).copied().unwrap_or(None)
}
fn sampler(n: i64) -> Sampler {
    [Sampler::Linear, Sampler::Nearest, Sampler::Mipmap].get(n as usize).copied().unwrap_or_default()
}
fn stencil(n: i64) -> StencilMode {
    use StencilMode::*;
    [None, FillNonZero, FillEvenOdd, Fringe, CoverNonZero, CoverEvenOdd].get(n as usize).copied().unwrap_or(None)
}
fn blend(n: i64) -> BlendMode {
    use BlendMode::*;
    [
        Normal,
        Add,
        Multiply,
        Screen,
        Darken,
        Lighten,
        Overlay,
        SoftLight,
        HardLight,
        ColorDodge,
        ColorBurn,
        Difference,
        Exclusion,
        Hue,
        Saturation,
        Color,
        Luminosity,
        SourceIn,
        SourceOut,
        SourceAtop,
        DestinationOver,
        DestinationIn,
        DestinationOut,
        DestinationAtop,
        Xor,
        Copy,
        Clear,
        Destination,
    ]
    .get(n as usize)
    .copied()
    .unwrap_or(Normal)
}
fn effect(n: i64) -> EffectKind {
    use EffectKind::*;
    [None, Blur, Shadow, Colorize, Brightness, Contrast, Custom, Saturation, Desaturate, ColorOverlay, Gamma, OpacityMask, InnerShadow].get(n as usize).copied().unwrap_or(None)
}

impl Run {
    fn dump(&mut self) {
        let dl = &self.dl;
        if std::env::var_os("DRAW_DETAIL").is_some() {
            // %.9g, as draw_run.cpp prints them
            let g = |x: f32| {
                let s = format!("{:.8e}", x as f64);
                let v: f64 = s.parse().unwrap_or(0.0);
                if x.is_nan() {
                    "nan".to_string()
                } else if x == 0.0 || (1e-5..1e9).contains(&v.abs()) {
                    let t = format!("{}", x);
                    t
                } else {
                    s
                }
            };
            for v in dl.vertices() {
                eprintln!("v {} {} {} {} {:08x}", g(v.pos.x), g(v.pos.y), g(v.uv.x), g(v.uv.y), v.col);
            }
            for p in dl.passes() {
                eprintln!("p {} {} {} {} d{} s{} {} {} bb {} {} {} {}", g(p.box_.x0), g(p.box_.y0), g(p.box_.x1), g(p.box_.y1), p.depth, p.scratch, p.tex_w, p.tex_h, g(p.back_box.x0), g(p.back_box.y0), g(p.back_box.x1), g(p.back_box.y1));
            }
            for p in dl.passes() {
                eprintln!("q {} {} {}", p.mipmap as i32, p.id.0, p.stencil as i32);
            }
            let c = dl.clip();
            eprintln!("z {} {} {} {} {} {} {} {}", dl.customs().len(), dl.shader_count(), g(c.x0), g(c.y0), g(c.x1), g(c.y1), g(dl.opacity()), dl.transform_flat() as i32);
            for q in dl.variant_params() {
                let s: Vec<String> = q.p.iter().map(|&x| g(x)).collect();
                eprintln!("vp {}", s.join(" "));
            }
        }
        for v in dl.vertices() {
            self.v.f(v.pos.x);
            self.v.f(v.pos.y);
            self.v.f(v.uv.x);
            self.v.f(v.uv.y);
            self.v.u32(v.col);
        }
        for &i in dl.indices() {
            self.i.u32(i);
        }
        let c = &mut self.c;
        for x in dl.commands() {
            c.rect(&x.clip);
            c.u32(x.tex);
            c.u32(x.idx_offset);
            c.u32(x.elem_count);
            c.i(x.pass);
            c.i(x.tex_pass);
            c.i(x.effect.kind as i32);
            c.f(x.effect.radius);
            c.f(x.effect.offset_x);
            c.f(x.effect.offset_y);
            c.u32(x.effect.color);
            c.f(x.effect.amount);
            c.i(x.effect.program);
            c.i(x.effect.custom as i32);
            c.i(x.variant as i32);
            c.i(x.vparams as i32);
            c.i(x.sampler as i32);
            c.i(x.blend as i32);
            c.u64(x.tex1.0);
            c.i(x.stencil as i32);
        }
        let p = &mut self.p;
        for q in dl.passes() {
            p.rect(&q.box_);
            p.i(q.depth);
            p.i(q.scratch);
            p.i(q.tex_w);
            p.i(q.tex_h);
            p.rect(&q.back_box);
            p.i(q.mipmap as i32);
            p.u64(q.id.0);
            p.i(q.stencil as i32);
        }
        for q in dl.variant_params() {
            for &x in &q.p {
                p.f(x);
            }
        }
        p.i(dl.customs().len() as i32);
        p.i(dl.shader_count());
        p.rect(&dl.clip());
        p.f(dl.opacity());
        p.i(dl.transform_flat() as i32);
    }

    fn op(&mut self, name: &str, a: &mut Args) {
        let dl = &mut self.dl;
        let r = &mut self.r;
        match name {
            "begin" => dl.begin(a.rect()),
            "shared" => {
                let (fr, uv, wt, ce, up) = (a.f(), a.v2(), a.n() as u32, a.f(), a.n() != 0);
                set_draw_shared(|s| {
                    s.fringe = fr;
                    s.white_uv = uv;
                    s.white_tex = wt;
                    s.circle_max_error = ce;
                    s.screen_rows_up = up;
                });
            }
            "push_clip" => {
                let rc = a.rect();
                dl.push_clip(rc, a.n() != 0);
            }
            "pop_clip" => dl.pop_clip(),
            "push_xf" => dl.push_transform(&a.mat()),
            "push_rot" => dl.push_transform(&Mat2D::rotation(a.f())),
            "push_around" => {
                let o = a.v2();
                dl.push_transform(&Mat2D::around(o, &Mat2D::rotation(a.f())));
            }
            "pop_xf" => dl.pop_transform(),
            "push_op" => dl.push_opacity(a.f()),
            "pop_op" => dl.pop_opacity(),
            "push_tex" => dl.push_texture(a.n() as u32),
            "pop_tex" => dl.pop_texture(),
            "sampler" => dl.set_sampler(sampler(a.n())),
            "stencil" => dl.set_stencil(stencil(a.n())),
            "need_stencil" => dl.need_stencil(a.n() as i32),
            "variant" => {
                let v = variant(a.n());
                let p = a.vp();
                dl.set_variant(v, Some(&p));
            }
            "variant_none" => dl.set_variant(Variant::None, None),
            "rect_filled" => {
                let (pa, pb, col, cr) = (a.v2(), a.v2(), a.n() as u32, a.corners());
                let fl = Flush { x: a.n() as i8, y: a.n() as i8 };
                dl.add_rect_filled(pa, pb, col, cr, fl);
            }
            "rect_grad" => {
                let (pa, pb, ga, gb, cr, angle) = (a.v2(), a.v2(), a.v2(), a.v2(), a.corners(), a.f());
                let stops = a.stops();
                dl.add_rect_gradient_over(pa, pb, &Gradient { stops: &stops, angle }, cr, ga, gb);
            }
            "rect_bordered" => {
                let (pa, pb, cr, bw, fill, col) = (a.v2(), a.v2(), a.corners(), a.f(), a.n() as u32, a.n() as u32);
                r.i(dl.add_rect_bordered(pa, pb, cr, bw, fill, col) as i32);
            }
            "rect" => {
                let (pa, pb, col, cr) = (a.v2(), a.v2(), a.n() as u32, a.corners());
                dl.add_rect(pa, pb, col, cr, a.f());
            }
            "line" => {
                let (pa, pb, col) = (a.v2(), a.v2(), a.n() as u32);
                dl.add_line(pa, pb, col, a.f());
            }
            "circle" => {
                let (c, rad, col) = (a.v2(), a.f(), a.n() as u32);
                dl.add_circle_filled(c, rad, col, a.n() as i32);
            }
            "tri" => {
                let (pa, pb, pc) = (a.v2(), a.v2(), a.v2());
                dl.add_triangle_filled(pa, pb, pc, a.n() as u32);
            }
            "poly" => {
                let col = a.n() as u32;
                let p = a.pts();
                dl.add_convex_poly_filled(&p, col);
            }
            "poly_grad" => {
                let (from, to) = (a.v2(), a.v2());
                let stops = a.stops();
                let p = a.pts();
                dl.add_convex_poly_gradient(&p, &Gradient { stops: &stops, angle: 0.0 }, from, to);
            }
            "polyline" => {
                let (col, closed, th) = (a.n() as u32, a.n() != 0, a.f());
                let p = a.pts();
                dl.add_polyline(&p, col, closed, th);
            }
            "image" => {
                let (t, pa, pb, u0, u1) = (a.n() as u32, a.v2(), a.v2(), a.v2(), a.v2());
                dl.add_image(t, pa, pb, u0, u1, a.n() as u32);
            }
            "image_quad" => {
                let t = a.n() as u32;
                let p = [a.v2(), a.v2(), a.v2(), a.v2()];
                let uv = [a.v2(), a.v2(), a.v2(), a.v2()];
                dl.add_image_quad(t, &p, &uv, a.n() as u32);
            }
            "path_line" => dl.path_line_to(a.v2()),
            "path_arc" => {
                let (c, rad, a0, a1) = (a.v2(), a.f(), a.f(), a.f());
                dl.path_arc_to(c, rad, a0, a1, a.n() as i32);
            }
            "path_rect" => {
                let (pa, pb) = (a.v2(), a.v2());
                dl.path_rect(pa, pb, a.corners());
            }
            "path_quad" => {
                let (c, p) = (a.v2(), a.v2());
                dl.path_bezier_quadratic_to(c, p, a.n() as i32);
            }
            "path_cubic" => {
                let (c0, c1, p) = (a.v2(), a.v2(), a.v2());
                dl.path_bezier_cubic_to(c0, c1, p, a.n() as i32);
            }
            "path_fill" => dl.path_fill_convex(a.n() as u32),
            "path_stroke" => {
                let (col, closed) = (a.n() as u32, a.n() != 0);
                dl.path_stroke(col, closed, a.f());
            }
            "path_clear" => dl.path_clear(),
            "prim_begin" => dl.prim_begin(),
            "prim_end" => dl.prim_end(),
            "prim_vtx" => {
                let (p, uv) = (a.v2(), a.v2());
                dl.prim_vtx(p, uv, a.n() as u32);
            }
            "prim_vtx_pm" => {
                let (p, uv) = (a.v2(), a.v2());
                dl.prim_vtx_pm(p, uv, a.n() as u32);
            }
            "prim_idx" => dl.prim_idx(a.n() as u32),
            "remap_uv" => {
                let from = a.n() as u32;
                dl.remap_uv(from, &a.mat());
            }
            "begin_layer" => {
                let (b, tw, th, mip, det, key) = (a.rect(), a.n() as i32, a.n() as i32, a.n() != 0, a.n() != 0, a.n() as u64);
                let id = dl.begin_layer(b, tw, th, mip, det, LayerKey(key));
                self.layers.push(id);
                r.i(id);
            }
            "end_layer" => {
                let fx = EffectParams { kind: effect(a.n()), radius: a.f(), offset_x: a.f(), offset_y: a.f(), color: a.n() as u32, amount: a.f(), program: a.n() as i32, custom: a.n() as i16 };
                let alpha = a.f();
                let has_own = a.n() != 0;
                let own = a.mat();
                let has_back = a.n() != 0;
                let mut back = LayerBack {
                    sampler: sampler(a.n()),
                    hide: a.n() != 0,
                    round_clip: a.n() != 0,
                    clip: a.rect(),
                    radii: a.corners(),
                    blend: blend(a.n()),
                    variant: variant(a.n()),
                    vp: a.vp(),
                    tex1: LayerKey(a.n() as u64),
                    map_frame: a.n() != 0,
                    ..LayerBack::default()
                };
                let has_proj = a.n() != 0;
                let mut proj = Mat3::default();
                for x in proj.m.iter_mut() {
                    *x = a.f();
                }
                back.uv_offset = a.n() != 0;
                back.over = a.rect();
                if has_proj {
                    back.proj = Some(proj);
                    back.grid = Some(grid3);
                }
                let mut p = a.n() as i32;
                if p < 0 {
                    p = self.layers.pop().unwrap_or(0);
                }
                dl.end_layer(p, &fx, alpha, if has_own { Some(&own) } else { None }, if has_back { Some(&back) } else { None });
            }
            "push_blend" => dl.push_blend(blend(a.n())),
            "pop_blend" => dl.pop_blend(),
            "add_shader" => {
                // g0..g2 are real ShaderEffect fragment sources, g3 a vertex stage
                let s = a.s();
                let s = match ["g0", "g1", "g2", "g3"].iter().position(|g| *g == s) {
                    Some(k) => SHADER_TEXT[k].to_string(),
                    None => s,
                };
                r.i(dl.add_shader(&s));
            }
            "add_custom" => {
                let mut c = CustomEffect::default();
                for x in c.u.iter_mut() {
                    *x = a.f();
                }
                for t in c.tex.iter_mut() {
                    *t = a.n() as u32;
                }
                for k in c.key.iter_mut() {
                    *k = LayerKey(a.n() as u64);
                }
                c.vertex = a.n() as i32;
                c.mesh_w = a.n() as i32;
                c.mesh_h = a.n() as i32;
                c.dp = a.f();
                r.i(dl.add_custom(&c));
                let mut mesh = Vec::new();
                effect_mesh(&c, 37, 23, &mut mesh);
                for x in mesh {
                    r.f(x);
                }
            }
            "tag_pass" => {
                let k = LayerKey(a.n() as u64);
                dl.tag_pass(k, a.n() as i32);
                r.i(dl.pass_of(k));
            }
            "record_begin" => self.marks.push(dl.record_begin()),
            "record_end" => {
                let slot = a.n() as usize;
                let o = a.v2();
                let Some(m) = self.marks.pop() else { return };
                let ok = dl.record_end(&m, o, &mut self.recs[slot]);
                r.i(ok as i32);
                let rec = &self.recs[slot];
                for v in &rec.vtx {
                    r.f(v.pos.x);
                    r.f(v.pos.y);
                    r.f(v.uv.x);
                    r.f(v.uv.y);
                    r.u32(v.col);
                }
                for &i in &rec.idx {
                    r.u32(i);
                }
                for q in &rec.runs {
                    r.rect(&q.clip);
                    r.i(q.own_clip as i32);
                    r.u32(q.tex);
                    r.u32(q.count);
                    r.i(q.sampler as i32);
                    r.i(q.blend as i32);
                    r.i(q.variant as i32);
                    r.i(q.vp as i32);
                }
                r.i(rec.vps.len() as i32);
            }
            "record_drop" => {
                if let Some(m) = self.marks.pop() {
                    dl.record_drop(&m);
                }
            }
            "replay" => {
                let slot = a.n() as usize;
                dl.replay(&self.recs[slot], a.v2());
            }
            "replay_fixed" => {
                let slot = a.n() as usize;
                self.spans[slot] = dl.replay_fixed(&self.recs[slot], a.v2());
            }
            "move_replayed" => {
                let slot = a.n() as usize;
                dl.move_replayed(&self.recs[slot], &self.spans[slot], a.v2());
            }
            "note_texture" => note_texture(a.n() as u32),
            "quiet" => quiet_texture_notes(a.n() != 0),
            "damage" => {
                let (w, h, clear) = (a.n() as i32, a.n() as i32, a.n() as u32);
                let (rc, full) = self.dt.frame(dl, w, h, clear);
                r.rect(&rc);
                r.i(full as i32);
            }
            "damage_known" => {
                let (rc, full) = self.dt.known(a.rect());
                r.rect(&rc);
                r.i(full as i32);
            }
            "damage_age" => {
                let (rc, full) = self.dt.for_age(a.n() as i32);
                r.rect(&rc);
                r.i(full as i32);
            }
            "not_shown" => self.dt.not_shown(),
            "damage_reset" => self.dt.reset(),
            "solid_at" => {
                let p = a.v2();
                r.u32(solid_color_at(dl, p, a.n() as u32));
            }
            "keys" => {
                let passes = dl.passes();
                let mut of_pass = vec![Vec::new(); passes.len()];
                let mut back_by = vec![-1; passes.len()];
                for (ci, c) in dl.commands().iter().enumerate() {
                    if c.pass >= 0 && (c.pass as usize) < passes.len() {
                        of_pass[c.pass as usize].push(ci as i32);
                    }
                    if c.tex_pass > 0 && (c.tex_pass as usize) < passes.len() {
                        back_by[c.tex_pass as usize] = ci as i32;
                    }
                }
                let mut key = Vec::new();
                layer_keys(dl, &of_pass, &back_by, &mut key);
                for k in key {
                    r.u64(k);
                }
                let mut levels = Vec::new();
                pass_levels(passes, &mut levels);
                for l in levels {
                    r.i(l);
                }
            }
            "misc" => {
                let (w, h) = (a.f(), a.f());
                let c = fit_corners(w, h, a.corners());
                for x in [c.tl, c.tr, c.br, c.bl] {
                    r.f(x);
                }
                let (p0, p1, p3) = (a.v2(), a.v2(), a.v2());
                let br = backdrop_region(p0, p1, p3, 0, 0, 300, 200, 320, 240);
                let b = br.unwrap_or_default();
                for x in [br.is_some() as i32, b.x, b.y, b.w, b.h] {
                    r.i(x);
                }
                for flip in [false, true] {
                    let q = backdrop_params(BlendMode::Overlay, p0, p1, p3, &b, 64, 48, flip);
                    for &x in &q.p {
                        r.f(x);
                    }
                }
                let deg = a.f();
                let m = Mat2D::rotation(deg) * Mat2D::scaling(w * 0.01 + 0.5, h * 0.01 + 0.5);
                let inv = m.invert();
                r.i(inv.is_some() as i32);
                let inv = inv.unwrap_or_default();
                for x in [inv.a, inv.b, inv.c, inv.d, inv.tx, inv.ty] {
                    r.f(x);
                }
                r.f(m.length_scale());
                r.i(m.keeps_rects() as i32);
            }
            // ---- paths ----
            "p_clear" => self.path.clear(),
            "p_tol" => self.path.set_tolerance(a.f()),
            "p_touching" => self.path.set_touching(a.n() != 0),
            "p_move" => self.path.move_to(a.v2()),
            "p_line" => self.path.line_to(a.v2()),
            "p_quad" => {
                let c = a.v2();
                self.path.quad_to(c, a.v2());
            }
            "p_cubic" => {
                let (c0, c1) = (a.v2(), a.v2());
                self.path.cubic_to(c0, c1, a.v2());
            }
            "p_arc_to" => {
                let (to, rx, ry, rot, large) = (a.v2(), a.f(), a.f(), a.f(), a.n() != 0);
                self.path.arc_to(to, rx, ry, rot, large, a.n() != 0);
            }
            "p_arc_centre" => {
                let (c, rad, a0) = (a.v2(), a.f(), a.f());
                self.path.arc_centre(c, rad, a0, a.f());
            }
            "p_close" => self.path.close(),
            "p_close_contour" => {
                let i = a.n();
                if i >= 0 && (i as usize) < self.path.contour_count() {
                    self.path.close_contour(i as usize);
                }
            }
            "p_svg" => {
                let rest = a.line.split_once(' ').map_or("", |(_, r)| r);
                let res = parse_svg_path(rest, &mut self.path);
                r.i(res.is_ok() as i32);
                r.bytes(res.err().unwrap_or_default().as_bytes());
            }
            "p_dump" => {
                let p = &self.path;
                r.i(p.contour_count() as i32);
                for i in 0..p.contour_count() {
                    r.i(p.contour_size(i) as i32);
                    r.i(p.contour_closed(i) as i32);
                    r.i(p.contour_dot(i) as i32);
                    for q in p.contour(i) {
                        r.f(q.x);
                        r.f(q.y);
                    }
                }
                let (lo, hi) = p.bounds();
                for x in [lo.x, lo.y, hi.x, hi.y, p.current().x, p.current().y] {
                    r.f(x);
                }
            }
            "fill_path" => {
                let col = a.n() as u32;
                let rule = if a.n() == 1 { FillRule::Winding } else { FillRule::OddEven };
                fill_path(dl, &self.path, col, rule);
            }
            "stroke_path" => {
                let col = a.n() as u32;
                let width = a.f();
                let cap = [Cap::Flat, Cap::Square, Cap::Round].get(a.n() as usize).copied().unwrap_or_default();
                let join = [Join::Miter, Join::Bevel, Join::Round].get(a.n() as usize).copied().unwrap_or_default();
                let s = StrokeStyle { width, cap, join, miter_limit: a.f(), miter_clip: a.n() != 0 };
                stroke_path(dl, &self.path, col, &s);
            }
            "stroke_overlaps" => r.i(stroke_overlaps(&self.path, a.f()) as i32),
            "p_dash" => {
                let off = a.f();
                let k = a.n();
                let pat: Vec<f32> = (0..k).map(|_| a.f()).collect();
                let mut dashed = Path::new();
                dash_path(&self.path, &pat, off, &mut dashed);
                self.path = dashed;
            }
            "p_split" => {
                let rule = if a.n() == 1 { FillRule::Winding } else { FillRule::OddEven };
                let mut split = Path::new();
                let did = split_crossings(&self.path, rule, &mut split);
                r.i(did as i32);
                if did {
                    self.path = split;
                }
            }
            "grad_begin" => {
                use rdil_render::gradient::*;
                let kind = [GradientKind::Linear, GradientKind::Radial, GradientKind::Conical].get(a.n() as usize).copied().unwrap_or_default();
                let spread = [GradientSpread::Pad, GradientSpread::Reflect, GradientSpread::Repeat].get(a.n() as usize).copied().unwrap_or_default();
                let (p0, p1, center, radius, focal, focal_radius, scale, angle_deg, clockwise) = (a.v2(), a.v2(), a.v2(), a.f(), a.v2(), a.f(), a.v2(), a.f(), a.n() != 0);
                self.gstops = a.stops();
                let spec = GradientSpec { kind, spread, p0, p1, center, radius, focal, focal_radius, scale, angle_deg, clockwise, stops: &self.gstops };
                let mark = begin_gradient(dl, &spec);
                r.i(mark.is_some() as i32);
                r.u32(mark.unwrap_or(0));
                self.gopen = mark.map(|m| (kind, p0, p1, center, radius, focal, focal_radius, scale, angle_deg, clockwise, m));
            }
            "grad_end" => {
                use rdil_render::gradient::*;
                if let Some((kind, p0, p1, center, radius, focal, focal_radius, scale, angle_deg, clockwise, m)) = self.gopen.take() {
                    let spec = GradientSpec { kind, spread: GradientSpread::Pad, p0, p1, center, radius, focal, focal_radius, scale, angle_deg, clockwise, stops: &self.gstops };
                    end_gradient(dl, &spec, m);
                }
            }
            "rect_shadow" => {
                use rdil_render::box_shadow::*;
                let s = RectShadowSpec { a: a.v2(), b: a.v2(), offset: a.v2(), blur: a.f(), spread: a.f(), radii: a.corners(), color: a.n() as u32, inset: false }; let _antialiasing = a.f(); // recorded, no longer read
                draw_rect_shadow(dl, &s);
            }
            "gauss_shadow" => {
                let (pa, pb, cr, radius, off, col, covered) = (a.v2(), a.v2(), a.corners(), a.f(), a.v2(), a.n() as u32, a.n() != 0);
                rdil_render::box_shadow::draw_gaussian_shadow(dl, pa, pb, cr, radius, off, col, covered);
            }
            "cm" => {
                use rdil_render::color_matrix as cm;
                let (b, c, s, z, zc, g, d, oc) = (a.f(), a.f(), a.f(), a.f(), a.n() as u32, a.f(), a.f(), a.n() as u32);
                let all = [cm::brightness(b), cm::contrast(c), cm::saturation(s), cm::desaturate(d), cm::overlay(oc), cm::colorize(zc, z), cm::gamma(g), cm::multi(b, c, s, z, zc), cm::brightness(b).then(&cm::contrast(c)).then(&cm::gamma(g))];
                for m in &all {
                    for &x in &m.params().p {
                        r.f(x);
                    }
                }
            }
            #[cfg(any(feature = "gl", feature = "d3d11", feature = "vulkan"))]
            "tex_dump" => {} // the textures are the GPU's: the pictures say
            #[cfg(not(any(feature = "gl", feature = "d3d11", feature = "vulkan")))]
            "tex_dump" => {
                let t = a.n() as u32;
                let got = rdil_render::gpu::texture_pixels(t);
                r.i(got.is_some() as i32);
                if let Some((w, h, fmt, px)) = got {
                    r.i(w);
                    r.i(h);
                    r.i(if fmt == rdil_render::gpu::Format::R8 { 0 } else { 1 });
                    r.bytes(&px);
                }
                r.u32(texture_version(t));
            }
            "p_contains" => {
                let q = a.v2();
                let rule = if a.n() == 1 { FillRule::Winding } else { FillRule::OddEven };
                r.i(path_fill_contains(&self.path, q, rule) as i32);
            }
            "fill_stencil" => {
                let col = a.n() as u32;
                let rule = if a.n() == 1 { FillRule::Winding } else { FillRule::OddEven };
                fill_path_stencil(dl, &self.path, col, rule);
            }
            "dump" => self.dump(),
            _ => {
                if !self.font_op(name, a) {
                    eprintln!("unknown op {name}");
                    std::process::exit(2);
                }
            }
        }
    }
}

fn main() {
    // The GL mode (run.ps1 -Gl): a hidden WGL context, as DIL's picture checks make theirs;
    // on Linux, EGL's surfaceless platform.
    #[cfg(all(feature = "d3d11", not(feature = "vulkan")))]
    let windows = d3d_mode::start().expect("a Direct3D 11 device and its windows");
    #[cfg(all(feature = "vulkan", any(feature = "gl", feature = "d3d11")))]
    rdil_render::gpu::select(rdil_render::gpu::Api::Vulkan);
    #[cfg(all(target_os = "linux", feature = "gl", not(feature = "vulkan")))]
    let _context = {
        use rdil_sys::linux::egl::{Context, Platform};
        // SAFETY: the surfaceless platform takes no native display.
        let context = unsafe { Context::create(Platform::Surfaceless, core::ptr::null_mut()) }.expect("an OpenGL context");
        assert!(context.make_current(None), "no surfaceless context");
        rdil_render::gpu::set_gl(context.load_gl().expect("OpenGL 3.3"));
        context
    };
    #[cfg(all(windows, feature = "gl", not(any(feature = "d3d11", feature = "vulkan"))))]
    let _context = {
        let context = rdil_sys::wgl::HiddenContext::new().expect("an OpenGL context");
        rdil_render::gpu::set_gl(context.load_gl().expect("OpenGL 3.3"));
        context
    };
    if !rdil_render::gpu::init() {
        eprintln!("the GPU backend did not start");
        std::process::exit(3);
    }
    // sixteen real textures first, as draw_run.cpp says why
    #[cfg(any(feature = "gl", feature = "d3d11", feature = "vulkan"))]
    for j in 0..16usize {
        let px: Vec<u8> = (0..64usize).map(|k| if k & 3 == 3 { 255 } else { (j * 53 + k * 29 + 17) as u8 }).collect();
        rdil_render::gpu::create_texture(4, 4, rdil_render::gpu::Format::Rgba8, Some(&px));
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    #[cfg(all(feature = "d3d11", not(feature = "vulkan")))]
    let mut count = 0;
    for path in stdin.lock().lines() {
        let path = path.unwrap_or_default();
        let path = path.trim_end_matches('\r').trim_start_matches('\u{feff}').to_string();
        if path.is_empty() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            let _ = writeln!(out, "{path} unreadable");
            continue;
        };
        set_draw_shared(|s| *s = DrawShared::default());
        quiet_texture_notes(false);
        let mut r = Run {
            dl: DrawList::new(),
            layers: Vec::new(),
            marks: Vec::new(),
            recs: vec![DrawRecording::default(); 8],
            spans: vec![ReplaySpan::default(); 8],
            dt: DamageTracker::default(),
            path: Path::new(),
            gstops: Vec::new(),
            gopen: None,
            fo: font_ops::FontRun::default(),
            v: Hash::new(),
            i: Hash::new(),
            c: Hash::new(),
            p: Hash::new(),
            r: Hash::new(),
        };
        r.r.trace = std::env::var_os("DRAW_DETAIL").is_some();
        for line in text.lines() {
            let mut a = Args { it: line.split_whitespace(), line };
            let Some(name) = a.it.next() else { continue };
            if name.starts_with('#') {
                continue;
            }
            r.op(name, &mut a);
        }
        r.dump();
        // the frame as the GPU draws it, twice: the second finds the first's layers kept
        #[cfg(any(feature = "gl", feature = "d3d11", feature = "vulkan"))]
        let frame = {
            let mut g = Hash::new();
            for _ in 0..2 {
                let mut px = Vec::new();
                g.i(rdil_render::gpu::render_to_rgba(&r.dl, 640, 480, &mut px) as i32);
                g.bytes(&px);
            }
            let st = rdil_render::gpu::last_stats();
            g.i(st.layers_drawn);
            g.i(st.layers_cached);
            g.i(st.effect_passes);
            // ...then only a damaged rectangle of it, cleared first; and once more by a
            // host that owns the context (draw_run.cpp says the same)
            let was = draw_shared();
            set_draw_shared(|s| {
                s.partial = true;
                s.partial_clear = true;
                s.damage = ClipRect::new(100.0, 80.5, 400.25, 300.0);
                s.clear = [0.2, 0.3, 0.4, 1.0];
            });
            let mut px = Vec::new();
            g.i(rdil_render::gpu::render_to_rgba(&r.dl, 640, 480, &mut px) as i32);
            g.bytes(&px);
            set_draw_shared(|s| {
                *s = was;
                s.gl_keep_host_state = false;
            });
            g.i(rdil_render::gpu::render_to_rgba(&r.dl, 640, 480, &mut px) as i32);
            g.bytes(&px);
            set_draw_shared(|s| *s = was);
            // ...and into the windows (draw_run.cpp says which and why)
            #[cfg(all(feature = "d3d11", not(feature = "vulkan")))]
            {
                if count % 5 == 4 {
                    rdil_render::gpu::d3d11::resize(windows.main, 320, 240);
                }
                d3d_mode::window_frame(&mut g, Some(windows.main), &r.dl, 640, 480, false, None);
                let damage = ClipRect::new(100.0, 80.5, 400.25, 300.0);
                set_draw_shared(|s| {
                    s.partial = true;
                    s.partial_clear = true;
                    s.damage = damage;
                    s.clear = [0.2, 0.3, 0.4, 1.0];
                });
                d3d_mode::window_frame(&mut g, Some(windows.main), &r.dl, 640, 480, true, Some(&damage));
                set_draw_shared(|s| *s = was);
                d3d_mode::window_frame(&mut g, if count % 2 == 1 { windows.second } else { windows.third }, &r.dl, 200, 150, false, None);
                count += 1;
            }
            g.text("G")
        };
        #[cfg(not(any(feature = "gl", feature = "d3d11", feature = "vulkan")))]
        let frame = String::new();
        let _ = writeln!(out, "{path}{}{}{}{}{}{frame}", r.v.text("V"), r.i.text("I"), r.c.text("C"), r.p.text("P"), r.r.text("R"));
        let _ = out.flush();
    }
    // last: a lost device, and everything made again (draw_run.cpp says the same)
    #[cfg(feature = "vulkan")]
    {
        use rdil_render::gpu;
        let mut g = Hash::new();
        let mut dl = DrawList::new();
        dl.begin(ClipRect::new(0.0, 0.0, 640.0, 480.0));
        dl.add_rect_filled(Vec2::new(20.0, 30.0), Vec2::new(300.5, 200.25), 0xFF30_60C0, Corners::all(0.0), Flush::default());
        dl.add_rect_filled(Vec2::new(150.0, 100.0), Vec2::new(600.0, 440.0), 0x8010_8040, Corners::all(0.0), Flush::default());
        let generation = gpu::generation();
        gpu::lost();
        rdil_render::font::graphics_lost();
        g.i(gpu::ready() as i32);
        g.i(gpu::generation() - generation);
        g.i(gpu::init() as i32);
        let mut px = Vec::new();
        g.i(gpu::render_to_rgba(&dl, 640, 480, &mut px) as i32);
        g.bytes(&px);
        gpu::shutdown();
        g.i(gpu::ready() as i32);
        let _ = writeln!(out, "end{}", g.text("G"));
    }
    // last: a lost device (draw_run.cpp says what follows)
    #[cfg(all(feature = "d3d11", not(feature = "vulkan")))]
    {
        use rdil_render::gpu::{self, d3d11 as d};
        let mut g = Hash::new();
        let mut dl = DrawList::new();
        dl.begin(ClipRect::new(0.0, 0.0, 640.0, 480.0));
        dl.add_rect_filled(Vec2::new(20.0, 30.0), Vec2::new(300.5, 200.25), 0xFF30_60C0, Corners::all(0.0), Flush::default());
        dl.add_rect_filled(Vec2::new(150.0, 100.0), Vec2::new(600.0, 440.0), 0x8010_8040, Corners::all(0.0), Flush::default());
        let generation = gpu::generation();
        d::simulate_loss();
        g.i(gpu::ready() as i32);
        d3d_mode::window_frame(&mut g, Some(windows.main), &dl, 640, 480, false, None);
        g.i(gpu::generation() - generation);
        g.i(gpu::ready() as i32);
        d3d_mode::window_frame(&mut g, windows.second, &dl, 200, 150, false, None);
        d3d_mode::window_frame(&mut g, windows.third, &dl, 200, 150, false, None);
        let mut px = Vec::new();
        g.i(gpu::render_to_rgba(&dl, 640, 480, &mut px) as i32);
        g.bytes(&px);
        for w in [windows.third, windows.second].into_iter().flatten() {
            d::destroy(w);
        }
        g.i(gpu::ready() as i32);
        d::destroy(windows.main);
        g.i(gpu::ready() as i32);
        g.i(gpu::generation() - generation);
        let _ = writeln!(out, "end{}", g.text("G"));
    }
}
