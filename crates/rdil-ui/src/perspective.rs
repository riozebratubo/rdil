//! Perspective (dil_perspective.cpp): an item turned out of the plane by a Rotation about
//! another axis, or by a Matrix4x4, drawn through a layer and put back as a grid through
//! the projection.

use crate::item::{ItemId, Tree};
use crate::paint::TransformStep;
use rdil_render::draw::{ClipRect, DrawList, Mat2D, Mat3, Vec2};
use rdil_render::font;

fn mul(o: &Mat3, i: &Mat3) -> Mat3 {
    let mut r = Mat3::default();
    for row in 0..3 {
        for col in 0..3 {
            r.m[row * 3 + col] = o.m[row * 3] * i.m[col] + o.m[row * 3 + 1] * i.m[3 + col] + o.m[row * 3 + 2] * i.m[6 + col];
        }
    }
    r
}

fn invert(a: &Mat3) -> Option<Mat3> {
    let m = &a.m;
    let c0 = m[4] * m[8] - m[5] * m[7];
    let c1 = m[5] * m[6] - m[3] * m[8];
    let c2 = m[3] * m[7] - m[4] * m[6];
    let det = m[0] * c0 + m[1] * c1 + m[2] * c2;
    if det > -1e-12 && det < 1e-12 {
        return None;
    }
    let k = 1.0 / det;
    Some(Mat3 {
        m: [
            c0 * k,
            (m[2] * m[7] - m[1] * m[8]) * k,
            (m[1] * m[5] - m[2] * m[4]) * k,
            c1 * k,
            (m[0] * m[8] - m[2] * m[6]) * k,
            (m[2] * m[3] - m[0] * m[5]) * k,
            c2 * k,
            (m[1] * m[6] - m[0] * m[7]) * k,
            (m[0] * m[4] - m[1] * m[3]) * k,
        ],
    })
}

/// One step as a projective map, about the item's corner `at`. A Rotation off the z axis
/// is a projected rotation: the turn, then a perspective from 1024 logical
/// pixels away, z dropped. A Matrix4x4 is its rows and columns 1, 2 and 4.
fn step_projective(s: &TransformStep, at: Vec2) -> Mat3 {
    match *s {
        TransformStep::Rotation { ox, oy, angle, axis } => {
            let [mut x, mut y, mut z] = axis;
            let len = (x * x + y * y + z * z).sqrt();
            let o = Vec2::new(at.x + ox, at.y + oy);
            if len <= 0.0 || (x == 0.0 && y == 0.0) {
                let a = if z < 0.0 { -angle } else { angle };
                return Mat3::of(&Mat2D::around(o, &Mat2D::rotation(a)));
            }
            x /= len;
            y /= len;
            z /= len;
            let r = angle * std::f32::consts::PI / 180.0;
            let (c, sn) = (r.cos(), r.sin());
            let ic = 1.0 - c;
            // The 1024 is logical pixels: dp here, so the same turn looks the same at any
            // density.
            let fs = font::frame_scale();
            let d = 1.0 / (1024.0 * if fs > 0.0 { fs } else { 1.0 });
            let rot = Mat3 { m: [x * x * ic + c, x * y * ic - z * sn, 0.0, y * x * ic + z * sn, y * y * ic + c, 0.0, -(x * z * ic - y * sn) * d, -(y * z * ic + x * sn) * d, 1.0] };
            mul(&mul(&Mat3::of(&Mat2D::translate(o.x, o.y)), &rot), &Mat3::of(&Mat2D::translate(-o.x, -o.y)))
        }
        TransformStep::Scale { ox, oy, sx, sy } => Mat3::of(&Mat2D::around(Vec2::new(at.x + ox, at.y + oy), &Mat2D::scaling(sx, sy))),
        TransformStep::Translate { dx, dy } => Mat3::of(&Mat2D::translate(dx, dy)),
        TransformStep::Matrix4x4(q) => {
            // in the item's own coordinates
            let m = Mat3 { m: [q.m[0][0], q.m[0][1], q.m[0][3], q.m[1][0], q.m[1][1], q.m[1][3], q.m[3][0], q.m[3][1], q.m[3][3]] };
            mul(&mul(&Mat3::of(&Mat2D::translate(at.x, at.y)), &m), &Mat3::of(&Mat2D::translate(-at.x, -at.y)))
        }
    }
}

/// The layer drawn back: a grid of 16 x 16 cells over the box, each corner placed by the
/// projection, so the picture comes out foreshortened rather than sheared.
pub(crate) fn grid(dl: &mut DrawList, m: &Mat3, b: ClipRect, tint: u32) {
    const N: u32 = 16;
    let base = dl.vtx_index();
    dl.prim_reserve((N * N * 6) as usize, ((N + 1) * (N + 1)) as usize);
    for j in 0..=N {
        for i in 0..=N {
            let (u, v) = (i as f32 / N as f32, j as f32 / N as f32);
            let p = Vec2::new(b.x0 + (b.x1 - b.x0) * u, b.y0 + (b.y1 - b.y0) * v);
            dl.prim_vtx(m.map(p), Vec2::new(u, v), tint);
        }
    }
    for j in 0..N {
        for i in 0..N {
            let a = base + (j * (N + 1) + i) as rdil_render::draw::DrawIdx;
            let c = a + (N + 1) as rdil_render::draw::DrawIdx;
            for k in [a, a + 1, c + 1, c + 1, c, a] {
                dl.prim_idx(k);
            }
        }
    }
}

impl Tree {
    /// Whether the item is turned out of the plane.
    pub fn projective(&self, id: ItemId) -> bool {
        self.get(id).and_then(|n| n.transform.as_deref()).is_some_and(|steps| {
            steps.iter().any(|s| match *s {
                TransformStep::Rotation { angle, axis, .. } => (axis[0] != 0.0 || axis[1] != 0.0) && angle != 0.0,
                TransformStep::Matrix4x4(q) => q.m[3][0] != 0.0 || q.m[3][1] != 0.0 || q.m[3][3] != 1.0,
                _ => false,
            })
        })
    }

    pub(crate) fn local_projective(&self, id: ItemId) -> Mat3 {
        let mut m = Mat3::default();
        let Some(n) = self.get(id) else { return m };
        let at = Vec2::new(n.frame.x, n.frame.y);
        if let Some(steps) = n.transform.as_deref() {
            for s in steps {
                m = mul(&step_projective(s, at), &m); // the first acts first
            }
        }
        mul(&m, &Mat3::of(&self.prop_transform(id)))
    }

    /// `p` through the item's projection undone; None when the projection flattens it.
    pub(crate) fn unproject(&self, id: ItemId, p: Vec2) -> Option<Vec2> {
        invert(&self.local_projective(id)).map(|inv| inv.map(p))
    }
}
