//! Signed distance field glyphs (stb_truetype 4406..4770): the winding by a ray from the
//! left, the distance to every line and quadratic curve (cubics are not handled, as in stb).
//! C's double promotions are kept: sqrt, pow, acos, cos and fmod run in f64.

use super::{FontInfo, VCURVE, VLINE, Vertex, f2i};

fn ray_intersect_bezier(orig: [f32; 2], ray: [f32; 2], q0: [f32; 2], q1: [f32; 2], q2: [f32; 2], hits: &mut [[f32; 2]; 2]) -> i32 {
    let q0perp = q0[1] * ray[0] - q0[0] * ray[1];
    let q1perp = q1[1] * ray[0] - q1[0] * ray[1];
    let q2perp = q2[1] * ray[0] - q2[0] * ray[1];
    let roperp = orig[1] * ray[0] - orig[0] * ray[1];
    let a = q0perp - 2.0 * q1perp + q2perp;
    let b = q1perp - q0perp;
    let c = q0perp - roperp;
    let (mut s0, mut s1) = (0f32, 0f32);
    let mut num_s = 0;
    if a != 0.0 {
        let discr = b * b - a * c;
        if discr > 0.0 {
            let rcpna = -1.0 / a;
            let d = (discr as f64).sqrt() as f32;
            s0 = (b + d) * rcpna;
            s1 = (b - d) * rcpna;
            if (0.0..=1.0).contains(&s0) {
                num_s = 1;
            }
            if d > 0.0 && (0.0..=1.0).contains(&s1) {
                if num_s == 0 {
                    s0 = s1;
                }
                num_s += 1;
            }
        }
    } else {
        s0 = c / (-2.0 * b);
        if (0.0..=1.0).contains(&s0) {
            num_s = 1;
        }
    }
    if num_s == 0 {
        return 0;
    }
    let rcp_len2 = 1.0 / (ray[0] * ray[0] + ray[1] * ray[1]);
    let (rayn_x, rayn_y) = (ray[0] * rcp_len2, ray[1] * rcp_len2);
    let q0d = q0[0] * rayn_x + q0[1] * rayn_y;
    let q1d = q1[0] * rayn_x + q1[1] * rayn_y;
    let q2d = q2[0] * rayn_x + q2[1] * rayn_y;
    let rod = orig[0] * rayn_x + orig[1] * rayn_y;
    let q10d = q1d - q0d;
    let q20d = q2d - q0d;
    let q0rd = q0d - rod;
    hits[0][0] = q0rd + s0 * (2.0 - 2.0 * s0) * q10d + s0 * s0 * q20d;
    hits[0][1] = a * s0 + b;
    if num_s > 1 {
        hits[1][0] = q0rd + s1 * (2.0 - 2.0 * s1) * q10d + s1 * s1 * q20d;
        hits[1][1] = a * s1 + b;
        2
    } else {
        1
    }
}

/// A line's crossing of the ray, as stb writes it for lines and degenerate curves.
fn line_crossing(x: f32, y: f32, x0: i32, y0: i32, x1: i32, y1: i32) -> i32 {
    if y > y0.min(y1) as f32 && y < y0.max(y1) as f32 && x > x0.min(x1) as f32 {
        let x_inter = (y - y0 as f32) / (y1 - y0) as f32 * (x1 - x0) as f32 + x0 as f32;
        if x_inter < x {
            return if y0 < y1 { 1 } else { -1 };
        }
    }
    0
}

fn compute_crossings_x(x: f32, mut y: f32, verts: &[Vertex]) -> i32 {
    let ray = [1f32, 0.0];
    let mut winding = 0;
    // y never passes through a vertex of the shape
    let y_frac = ((y as f64) % 1.0) as f32;
    if y_frac < 0.01 {
        y += 0.01;
    } else if y_frac > 0.99 {
        y -= 0.01;
    }
    let orig = [x, y];
    let prev = |i: usize| {
        if i > 0 { verts[i - 1] } else { Vertex::default() }
    };
    for (i, v) in verts.iter().enumerate() {
        if v.kind == VLINE {
            let p = prev(i);
            winding += line_crossing(x, y, p.x as i32, p.y as i32, v.x as i32, v.y as i32);
        }
        if v.kind == VCURVE {
            let p = prev(i);
            let (x0, y0) = (p.x as i32, p.y as i32);
            let (x1, y1) = (v.cx as i32, v.cy as i32);
            let (x2, y2) = (v.x as i32, v.y as i32);
            let ax = x0.min(x1.min(x2));
            let ay = y0.min(y1.min(y2));
            let by = y0.max(y1.max(y2));
            if y > ay as f32 && y < by as f32 && x > ax as f32 {
                let q0 = [x0 as f32, y0 as f32];
                let q1 = [x1 as f32, y1 as f32];
                let q2 = [x2 as f32, y2 as f32];
                if q0 == q1 || q1 == q2 {
                    winding += line_crossing(x, y, p.x as i32, p.y as i32, v.x as i32, v.y as i32);
                } else {
                    let mut hits = [[0f32; 2]; 2];
                    let num_hits = ray_intersect_bezier(orig, ray, q0, q1, q2, &mut hits);
                    if num_hits >= 1 && hits[0][0] < 0.0 {
                        winding += if hits[0][1] < 0.0 { -1 } else { 1 };
                    }
                    if num_hits >= 2 && hits[1][0] < 0.0 {
                        winding += if hits[1][1] < 0.0 { -1 } else { 1 };
                    }
                }
            }
        }
    }
    winding
}

fn cuberoot(x: f32) -> f32 {
    let third = (1.0f32 / 3.0) as f64;
    if x < 0.0 { -(((-x) as f64).powf(third) as f32) } else { (x as f64).powf(third) as f32 }
}

/// x^3 + a*x^2 + b*x + c = 0: the real roots into `r`, how many.
#[allow(clippy::excessive_precision, clippy::approx_constant)]
fn solve_cubic(a: f32, b: f32, c: f32, r: &mut [f32; 3]) -> i32 {
    let s = -a / 3.0;
    let p = b - a * a / 3.0;
    let q = a * (2.0 * a * a - 9.0 * b) / 27.0 + c;
    let p3 = p * p * p;
    let d = q * q + 4.0 * p3 / 27.0;
    if d >= 0.0 {
        let z = (d as f64).sqrt() as f32;
        let u = cuberoot((-q + z) / 2.0);
        let v = cuberoot((-q - z) / 2.0);
        r[0] = s + u + v;
        1
    } else {
        let u = ((-p / 3.0) as f64).sqrt() as f32;
        let v = ((-((-27.0 / p3) as f64).sqrt() * q as f64 / 2.0).acos() as f32) / 3.0;
        let m = (v as f64).cos() as f32;
        let n = ((v as f64 - 3.141592 / 2.0).cos() as f32) * 1.732_050_808_f32;
        r[0] = s + u * 2.0 * m;
        r[1] = s - u * (m + n);
        r[2] = s - u * (m - n);
        3
    }
}

/// stbtt_GetGlyphSDF: the glyph's distance field, with (w, h, xoff, yoff); None when the
/// scale is 0 or the glyph has no box.
pub fn get_glyph_sdf(info: &FontInfo, scale: f32, glyph: i32, padding: i32, onedge_value: u8, pixel_dist_scale: f32) -> Option<(Vec<u8>, i32, i32, i32, i32)> {
    let scale_x = scale;
    if scale == 0.0 {
        return None;
    }
    let (mut ix0, mut iy0, mut ix1, mut iy1) = info.glyph_bitmap_box_subpixel(glyph, scale, scale, 0.0, 0.0);
    if ix0 == ix1 || iy0 == iy1 {
        return None;
    }
    ix0 -= padding;
    iy0 -= padding;
    ix1 += padding;
    iy1 += padding;
    let (w, h) = (ix1 - ix0, iy1 - iy0);
    // y downwards
    let scale_y = -scale;
    let verts = info.glyph_shape(glyph);
    let nv = verts.len();
    let mut data = vec![0u8; (w.max(0) * h.max(0)) as usize];
    let mut precompute = vec![0f32; nv];
    let mut j = nv.wrapping_sub(1);
    for i in 0..nv {
        let (vi, vj) = (verts[i], verts[j]);
        if vi.kind == VLINE {
            let (x0, y0) = (vi.x as f32 * scale_x, vi.y as f32 * scale_y);
            let (x1, y1) = (vj.x as f32 * scale_x, vj.y as f32 * scale_y);
            let dist = (((x1 - x0) * (x1 - x0) + (y1 - y0) * (y1 - y0)) as f64).sqrt() as f32;
            precompute[i] = if dist == 0.0 { 0.0 } else { 1.0 / dist };
        } else if vi.kind == VCURVE {
            let (x2, y2) = (vj.x as f32 * scale_x, vj.y as f32 * scale_y);
            let (x1, y1) = (vi.cx as f32 * scale_x, vi.cy as f32 * scale_y);
            let (x0, y0) = (vi.x as f32 * scale_x, vi.y as f32 * scale_y);
            let (bx, by) = (x0 - 2.0 * x1 + x2, y0 - 2.0 * y1 + y2);
            let len2 = bx * bx + by * by;
            precompute[i] = if len2 != 0.0 { 1.0 / (bx * bx + by * by) } else { 0.0 };
        }
        j = i;
    }
    let prev = |i: usize| {
        if i > 0 { verts[i - 1] } else { Vertex::default() }
    };
    let sqrtf = |v: f32| (v as f64).sqrt() as f32;
    for y in iy0..iy1 {
        for x in ix0..ix1 {
            let mut min_dist = 999999.0f32;
            let sx = x as f32 + 0.5;
            let sy = y as f32 + 0.5;
            let x_gspace = sx / scale_x;
            let y_gspace = sy / scale_y;
            let winding = compute_crossings_x(x_gspace, y_gspace, &verts);
            for i in 0..nv {
                let v = verts[i];
                let (x0, y0) = (v.x as f32 * scale_x, v.y as f32 * scale_y);
                if v.kind == VLINE && precompute[i] != 0.0 {
                    let p = prev(i);
                    let (x1, y1) = (p.x as f32 * scale_x, p.y as f32 * scale_y);
                    let dist2 = (x0 - sx) * (x0 - sx) + (y0 - sy) * (y0 - sy);
                    if dist2 < min_dist * min_dist {
                        min_dist = sqrtf(dist2);
                    }
                    let dist = (((x1 - x0) * (y0 - sy) - (y1 - y0) * (x0 - sx)) as f64).abs() as f32 * precompute[i];
                    if dist < min_dist {
                        let (dx, dy) = (x1 - x0, y1 - y0);
                        let (px, py) = (x0 - sx, y0 - sy);
                        let t = -(px * dx + py * dy) / (dx * dx + dy * dy);
                        if (0.0..=1.0).contains(&t) {
                            min_dist = dist;
                        }
                    }
                } else if v.kind == VCURVE {
                    let p = prev(i);
                    let (x2, y2) = (p.x as f32 * scale_x, p.y as f32 * scale_y);
                    let (x1, y1) = (v.cx as f32 * scale_x, v.cy as f32 * scale_y);
                    let fmin = |a: f32, b: f32| if a < b { a } else { b };
                    let fmax = |a: f32, b: f32| if a < b { b } else { a };
                    let box_x0 = fmin(fmin(x0, x1), x2);
                    let box_y0 = fmin(fmin(y0, y1), y2);
                    let box_x1 = fmax(fmax(x0, x1), x2);
                    let box_y1 = fmax(fmax(y0, y1), y2);
                    if sx > box_x0 - min_dist && sx < box_x1 + min_dist && sy > box_y0 - min_dist && sy < box_y1 + min_dist {
                        let mut num = 0usize;
                        let (ax, ay) = (x1 - x0, y1 - y0);
                        let (bx, by) = (x0 - 2.0 * x1 + x2, y0 - 2.0 * y1 + y2);
                        let (mx, my) = (x0 - sx, y0 - sy);
                        let mut res = [0f32; 3];
                        let a_inv = precompute[i];
                        if a_inv == 0.0 {
                            // second degree: the quadratic formula
                            let a = 3.0 * (ax * bx + ay * by);
                            let b = 2.0 * (ax * ax + ay * ay) + (mx * bx + my * by);
                            let c = mx * ax + my * ay;
                            if a == 0.0 {
                                if b != 0.0 {
                                    res[num] = -c / b;
                                    num += 1;
                                }
                            } else {
                                let discriminant = b * b - 4.0 * a * c;
                                if discriminant < 0.0 {
                                    num = 0;
                                } else {
                                    let root = sqrtf(discriminant);
                                    res[0] = (-b - root) / (2.0 * a);
                                    res[1] = (-b + root) / (2.0 * a);
                                    num = 2;
                                }
                            }
                        } else {
                            let b = 3.0 * (ax * bx + ay * by) * a_inv;
                            let c = (2.0 * (ax * ax + ay * ay) + (mx * bx + my * by)) * a_inv;
                            let d = (mx * ax + my * ay) * a_inv;
                            num = solve_cubic(b, c, d, &mut res) as usize;
                        }
                        let dist2 = (x0 - sx) * (x0 - sx) + (y0 - sy) * (y0 - sy);
                        if dist2 < min_dist * min_dist {
                            min_dist = sqrtf(dist2);
                        }
                        for &t in res.iter().take(num) {
                            if (0.0..=1.0).contains(&t) {
                                let it = 1.0 - t;
                                let px = it * it * x0 + 2.0 * t * it * x1 + t * t * x2;
                                let py = it * it * y0 + 2.0 * t * it * y1 + t * t * y2;
                                let dist2 = (px - sx) * (px - sx) + (py - sy) * (py - sy);
                                if dist2 < min_dist * min_dist {
                                    min_dist = sqrtf(dist2);
                                }
                            }
                        }
                    }
                }
            }
            if winding == 0 {
                min_dist = -min_dist; // outside: negative
            }
            // NaN stays NaN, as through C's two comparisons
            let val = (onedge_value as f32 + pixel_dist_scale * min_dist).clamp(0.0, 255.0);
            data[((y - iy0) * w + (x - ix0)) as usize] = f2i(val) as u8;
        }
    }
    Some((data, w, h, ix0, iy0))
}
