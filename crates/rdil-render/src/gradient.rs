//! Linear, radial and conical gradients through a shader (DIL's dil_gradient.h/.cpp):
//! the stops baked into a 256-texel ramp, a row of a small RGBA "gradient
//! atlas"; what is drawn between begin_gradient() and end_gradient() uses the Gradient
//! variant with its uv rewritten to the gradient's own space. Thread-local state (D16).

use crate::draw::{DrawIdx, DrawList, GradientStop, Mat2D, TextureId, Variant, VariantParams, VariantShader, Vec2, draw_list_begins, f2u, register_variant_shader};
use crate::gpu;
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GradientKind {
    #[default]
    Linear,
    Radial,
    Conical,
}

/// Past the ends: PadSpread, ReflectSpread, RepeatSpread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GradientSpread {
    #[default]
    Pad,
    Reflect,
    Repeat,
}

/// A gradient, in the coordinates being drawn in.
#[derive(Clone, Copy, Debug)]
pub struct GradientSpec<'s> {
    pub kind: GradientKind,
    pub spread: GradientSpread,
    /// linear: from p0 (0) to p1 (1)
    pub p0: Vec2,
    pub p1: Vec2,
    /// radial: the circle at `center` of `radius` is 1, the focal one is 0; `scale` an ellipse
    pub center: Vec2,
    pub radius: f32,
    pub focal: Vec2,
    pub focal_radius: f32,
    pub scale: Vec2,
    /// conical: 0 at this angle, growing counter-clockwise (radial: the ellipse's turn)
    pub angle_deg: f32,
    pub clockwise: bool,
    pub stops: &'s [GradientStop],
}

impl Default for GradientSpec<'_> {
    fn default() -> Self {
        GradientSpec {
            kind: GradientKind::Linear,
            spread: GradientSpread::Pad,
            p0: Vec2::default(),
            p1: Vec2::default(),
            center: Vec2::default(),
            radius: 1.0,
            focal: Vec2::default(),
            focal_radius: 0.0,
            scale: Vec2::new(1.0, 1.0),
            angle_deg: 0.0,
            clockwise: false,
            stops: &[],
        }
    }
}

const W: usize = 256;
const ROWS: usize = 64;
/// Pages the atlas may grow to in a frame of many gradients.
const MAX_PAGES: usize = 16;

#[derive(Clone, Default)]
struct Row {
    stops: Vec<GradientStop>,
    used: u64,
    list: u64,
    live: bool,
}

struct Atlas {
    px: Vec<u32>,
    rows: Vec<Row>,
    tex: TextureId,
    generation: i32,
}

impl Default for Atlas {
    fn default() -> Atlas {
        Atlas { px: Vec::new(), rows: vec![Row::default(); ROWS], tex: 0, generation: -1 }
    }
}

thread_local! {
    static PAGES: RefCell<Vec<Atlas>> = const { RefCell::new(Vec::new()) };
    static CLOCK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn lerp_col(a: u32, b: u32, t: f32) -> u32 {
    let mut out = 0u32;
    for s in (0..32).step_by(8) {
        let (x, y) = (((a >> s) & 0xFF) as f32, ((b >> s) & 0xFF) as f32);
        out |= f2u(x + (y - x) * t + 0.5) << s;
    }
    out
}

/// A straight colour, premultiplied.
fn premul(c: u32) -> u32 {
    let a = c >> 24;
    if a == 255 {
        return c;
    }
    let mut out = a << 24;
    for s in (0..24).step_by(8) {
        let t = ((c >> s) & 0xFF) * a + 128;
        out |= ((t + (t >> 8)) >> 8) << s;
    }
    out
}

/// The colour at `t`, premultiplied and between premultiplied stops, as tables are baked.
fn colour_at(s: &[GradientStop], t: f32) -> u32 {
    let n = s.len();
    if t <= s[0].at {
        return premul(s[0].col);
    }
    for i in 0..n - 1 {
        let (a, b) = (s[i].at, s[i + 1].at);
        if t >= a && t <= b {
            return if b > a { lerp_col(premul(s[i].col), premul(s[i + 1].col), (t - a) / (b - a)) } else { premul(s[i + 1].col) };
        }
    }
    premul(s[n - 1].col)
}

fn bake(a: &mut Atlas, row: usize, s: &[GradientStop]) {
    for x in 0..W {
        a.px[row * W + x] = colour_at(s, x as f32 / (W - 1) as f32);
    }
}

fn same(v: &[GradientStop], s: &[GradientStop]) -> bool {
    v.len() == s.len() && v.iter().zip(s).all(|(a, b)| a.at == b.at && a.col == b.col)
}

fn bytes(px: &[u32]) -> Vec<u8> {
    px.iter().flat_map(|c| c.to_le_bytes()).collect()
}

/// A page with a texture of this context; false when none can be made.
fn page_ready(a: &mut Atlas) -> bool {
    if a.px.is_empty() {
        a.px = vec![0; W * ROWS];
    }
    if a.generation != gpu::generation() || a.tex == 0 {
        a.tex = gpu::create_texture(W as i32, ROWS as i32, gpu::Format::Rgba8, Some(&bytes(&a.px)));
        a.generation = gpu::generation();
    }
    a.tex != 0
}

/// A row commands still to be rendered sample (the list begun last or the one before).
fn in_use(r: &Row) -> bool {
    r.live && r.list + 1 >= draw_list_begins()
}

/// The page and row holding these stops, baked and uploaded.
fn row_for(s: &[GradientStop]) -> Option<(usize, usize)> {
    PAGES.with(|ps| {
        let mut ps = ps.borrow_mut();
        let clock = CLOCK.with(|c| {
            c.set(c.get() + 1);
            c.get()
        });
        let now = draw_list_begins();
        // already baked
        for p in 0..ps.len() {
            for r in 0..ROWS {
                if ps[p].rows[r].live && same(&ps[p].rows[r].stops, s) {
                    if !page_ready(&mut ps[p]) {
                        return None;
                    }
                    ps[p].rows[r].used = clock;
                    ps[p].rows[r].list = now;
                    return Some((p, r));
                }
            }
        }
        // a free row, else the least recently used one not in use, else a page of its own
        let (mut bp, mut br): (i32, usize) = (-1, 0);
        'free: for p in 0..ps.len() {
            for r in 0..ROWS {
                if !ps[p].rows[r].live {
                    bp = p as i32;
                    br = r;
                    break 'free;
                }
            }
        }
        if bp < 0 {
            for p in 0..ps.len() {
                for r in 0..ROWS {
                    let row = &ps[p].rows[r];
                    if !in_use(row) && (bp < 0 || row.used < ps[bp as usize].rows[br].used) {
                        bp = p as i32;
                        br = r;
                    }
                }
            }
        }
        if bp < 0 {
            if ps.len() >= MAX_PAGES {
                return None;
            }
            ps.push(Atlas::default());
            bp = ps.len() as i32 - 1;
            br = 0;
        }
        let a = &mut ps[bp as usize];
        if !page_ready(a) {
            return None;
        }
        let row = &mut a.rows[br];
        row.stops = s.to_vec();
        row.used = clock;
        row.list = now;
        row.live = true;
        bake(a, br, s);
        let line = bytes(&a.px[br * W..(br + 1) * W]);
        gpu::update_texture(a.tex, 0, br as i32, W as i32, 1, gpu::Format::Rgba8, &line);
        Some((bp as usize, br))
    })
}

static SHADERS: VariantShader = VariantShader { glsl: Some(rdil_shaders::variant_glsl::GRADIENT), d3d11: crate::gpu::d3d11_code!(PS_GRADIENT), spirv: crate::gpu::spirv_code!(GRADIENT_FRAG), msl: crate::gpu::msl_code!(MSL_GRADIENT_FRAG, "dil_GradientFrag").0, msl_entry: crate::gpu::msl_code!(MSL_GRADIENT_FRAG, "dil_GradientFrag").1 };

/// Starts drawing with `g`: what is drawn until end_gradient() is coloured by it (draw it
/// white; its alpha carries the fringe and the opacity). Where the vertices began, or None
/// when there is no room for the ramp this frame (then nothing is set).
pub fn begin_gradient(dl: &mut DrawList, g: &GradientSpec) -> Option<DrawIdx> {
    if g.stops.is_empty() {
        return None;
    }
    let (page, row) = row_for(g.stops)?;
    register_variant_shader(Variant::Gradient, Some(&SHADERS));
    let mut vp = VariantParams::default();
    vp.p[0] = match g.kind {
        GradientKind::Linear => 0.0,
        GradientKind::Radial => 1.0,
        GradientKind::Conical => 2.0,
    };
    vp.p[1] = match g.spread {
        GradientSpread::Pad => 0.0,
        GradientSpread::Reflect => 1.0,
        GradientSpread::Repeat => 2.0,
    };
    vp.p[2] = (row as f32 + 0.5) / ROWS as f32;
    vp.p[3] = g.angle_deg / 360.0;
    if g.kind == GradientKind::Radial {
        // the outer circle the unit circle at the origin, the ellipse undone
        let r = if g.radius > 1e-6 { g.radius } else { 1e-6 };
        let k = -g.angle_deg * crate::draw::PI / 180.0; // DIL's 3.14159265f is this f32
        let (cs, sn) = (k.cos(), k.sin());
        let sx = if g.scale.x > 1e-6 { g.scale.x } else { 1e-6 };
        let sy = if g.scale.y > 1e-6 { g.scale.y } else { 1e-6 };
        let (dx, dy) = (g.focal.x - g.center.x, g.focal.y - g.center.y);
        vp.p[4] = (cs * dx - sn * dy) / (r * sx);
        vp.p[5] = (sn * dx + cs * dy) / (r * sy);
        vp.p[6] = g.focal_radius / r;
    }
    let tex = PAGES.with(|ps| ps.borrow()[page].tex);
    dl.push_texture(tex);
    dl.set_variant(Variant::Gradient, Some(&vp));
    Some(dl.vtx_index())
}

/// Ends a gradient begun at `mark`: each vertex's uv is where it is in gradient space.
pub fn end_gradient(dl: &mut DrawList, g: &GradientSpec, mark: DrawIdx) {
    let m = match g.kind {
        GradientKind::Linear => {
            let d = Vec2::new(g.p1.x - g.p0.x, g.p1.y - g.p0.y);
            let l2 = d.x * d.x + d.y * d.y;
            let k = if l2 > 1e-12 { 1.0 / l2 } else { 0.0 };
            Mat2D { a: d.x * k, c: d.y * k, tx: -(g.p0.x * d.x + g.p0.y * d.y) * k, b: 0.0, d: 0.0, ty: 0.0 }
        }
        GradientKind::Radial => {
            let r = if g.radius > 1e-6 { g.radius } else { 1e-6 };
            let sx = if g.scale.x > 1e-6 { g.scale.x } else { 1e-6 };
            let sy = if g.scale.y > 1e-6 { g.scale.y } else { 1e-6 };
            let to = Mat2D::translate(-g.center.x, -g.center.y);
            let rot = Mat2D::rotation(-g.angle_deg);
            let sc = Mat2D::scaling(1.0 / (r * sx), 1.0 / (r * sy));
            sc * rot * to
        }
        GradientKind::Conical => {
            // with y turned up the shader's angle is a clockwise one
            let m = Mat2D::translate(-g.center.x, -g.center.y);
            if g.clockwise { Mat2D::scaling(1.0, -1.0) * m } else { m }
        }
    };
    dl.remap_uv(mark, &m);
    dl.set_variant(Variant::None, None);
    dl.pop_texture();
}
