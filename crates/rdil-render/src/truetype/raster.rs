//! The anti-aliasing rasteriser (stb_truetype 2765..3800, version 2) and the prefilter
//! (4024..4218): curves flattened to polygons, edges sorted by stb's own quicksort and
//! insertion sort (its order decides the order coverage is summed in), and each scanline's
//! exact area coverage. The active edges are kept head-last in a Vec, so walking it from the
//! back is stb's walk of its linked list.

use super::{FontInfo, VCUBIC, VCURVE, VLINE, VMOVE, Vertex, f2i};

/// A coverage bitmap being written: `pixels[y * stride + x]`.
pub struct Bitmap<'p> {
    pub w: i32,
    pub h: i32,
    pub stride: i32,
    pub pixels: &'p mut [u8],
}

#[derive(Clone, Copy, Debug, Default)]
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    invert: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Active {
    fx: f32,
    fdx: f32,
    fdy: f32,
    direction: f32,
    sy: f32,
    ey: f32,
}

fn new_active(e: &Edge, off_x: i32, start_point: f32) -> Active {
    let dxdy = (e.x1 - e.x0) / (e.y1 - e.y0);
    let mut z = Active { fdx: dxdy, fdy: if dxdy != 0.0 { 1.0 / dxdy } else { 0.0 }, ..Active::default() };
    z.fx = e.x0 + dxdy * (start_point - e.y0);
    z.fx -= off_x as f32;
    z.direction = if e.invert { 1.0 } else { -1.0 };
    z.sy = e.y0;
    z.ey = e.y1;
    z
}

/// stbtt__handle_clipped_edge: `buf[base + x]`, base being where stb's scanline pointer
/// points (the fill row is passed one before itself).
#[allow(clippy::too_many_arguments)]
fn handle_clipped_edge(buf: &mut [f32], base: isize, x: i32, e: &Active, mut x0: f32, mut y0: f32, mut x1: f32, mut y1: f32) {
    if y0 == y1 || y0 > e.ey || y1 < e.sy {
        return;
    }
    if y0 < e.sy {
        x0 += (x1 - x0) * (e.sy - y0) / (y1 - y0);
        y0 = e.sy;
    }
    if y1 > e.ey {
        x1 += (x1 - x0) * (e.ey - y1) / (y1 - y0);
        y1 = e.ey;
    }
    let xf = x as f32;
    let at = base + x as isize;
    let Some(cell) = (if at >= 0 { buf.get_mut(at as usize) } else { None }) else {
        return;
    };
    if x0 <= xf && x1 <= xf {
        *cell += e.direction * (y1 - y0);
    } else if x0 >= (x + 1) as f32 && x1 >= (x + 1) as f32 {
    } else {
        *cell += e.direction * (y1 - y0) * (1.0 - ((x0 - xf) + (x1 - xf)) / 2.0); // coverage = 1 - average x
    }
}

fn sized_trapezoid_area(height: f32, top_width: f32, bottom_width: f32) -> f32 {
    (top_width + bottom_width) / 2.0 * height
}

fn position_trapezoid_area(height: f32, tx0: f32, tx1: f32, bx0: f32, bx1: f32) -> f32 {
    sized_trapezoid_area(height, tx1 - tx0, bx1 - bx0)
}

fn sized_triangle_area(height: f32, width: f32) -> f32 {
    height * width / 2.0
}

/// stbtt__fill_active_edges_new: the scanline row is `buf[0..len]`, the fill row
/// `buf[fill..fill + len + 1]`.
fn fill_active_edges(buf: &mut [f32], fill: usize, len: i32, active: &[Active], y_top: f32) {
    let y_bottom = y_top + 1.0;
    let lenf = len as f32;
    let fillm1 = fill as isize - 1;
    for e in active.iter().rev() {
        if e.fdx == 0.0 {
            let x0 = e.fx;
            if x0 < lenf {
                if x0 >= 0.0 {
                    handle_clipped_edge(buf, 0, f2i(x0), e, x0, y_top, x0, y_bottom);
                    handle_clipped_edge(buf, fillm1, f2i(x0) + 1, e, x0, y_top, x0, y_bottom);
                } else {
                    handle_clipped_edge(buf, fillm1, 0, e, x0, y_top, x0, y_bottom);
                }
            }
            continue;
        }
        let mut x0 = e.fx;
        let mut dx = e.fdx;
        let mut xb = x0 + dx;
        let mut dy = e.fdy;
        // the segment clipped to this scanline
        let (mut x_top, mut sy0) = if e.sy > y_top { (x0 + dx * (e.sy - y_top), e.sy) } else { (x0, y_top) };
        let (mut x_bottom, mut sy1) = if e.ey < y_bottom { (x0 + dx * (e.ey - y_top), e.ey) } else { (xb, y_bottom) };
        if x_top >= 0.0 && x_bottom >= 0.0 && x_top < lenf && x_bottom < lenf {
            if f2i(x_top) == f2i(x_bottom) {
                // only one pixel
                let x = f2i(x_top);
                let height = (sy1 - sy0) * e.direction;
                buf[x as usize] += position_trapezoid_area(height, x_top, x as f32 + 1.0, x_bottom, x as f32 + 1.0);
                buf[fill + x as usize] += height; // everything right of it is filled
            } else {
                // 2+ pixels
                if x_top > x_bottom {
                    // flipped vertically: the signed area is the same
                    sy0 = y_bottom - (sy0 - y_top);
                    sy1 = y_bottom - (sy1 - y_top);
                    std::mem::swap(&mut sy0, &mut sy1);
                    std::mem::swap(&mut x_bottom, &mut x_top);
                    dx = -dx;
                    dy = -dy;
                    std::mem::swap(&mut x0, &mut xb);
                }
                let _ = dx;
                let x1 = f2i(x_top);
                let x2 = f2i(x_bottom);
                let mut y_crossing = y_top + dy * ((x1 + 1) as f32 - x0);
                let mut y_final = y_top + dy * (x2 as f32 - x0);
                if y_crossing > y_bottom {
                    y_crossing = y_bottom;
                }
                let sign = e.direction;
                let mut area = sign * (y_crossing - sy0);
                buf[x1 as usize] += sized_triangle_area(area, (x1 + 1) as f32 - x_top);
                if y_final > y_bottom {
                    let denom = x2 - (x1 + 1);
                    y_final = y_bottom;
                    if denom != 0 {
                        dy = (y_final - y_crossing) / denom as f32;
                    }
                }
                let step = sign * dy * 1.0;
                for x in x1 + 1..x2 {
                    buf[x as usize] += area + step / 2.0;
                    area += step;
                }
                buf[x2 as usize] += area + sign * position_trapezoid_area(sy1 - y_final, x2 as f32, x2 as f32 + 1.0, x_bottom, x2 as f32 + 1.0);
                buf[fill + x2 as usize] += sign * (sy1 - sy0);
            }
        } else {
            // the edge leaves the box: stb's brute force, every pixel
            for x in 0..len {
                let y0 = y_top;
                let x1 = x as f32;
                let x2 = (x + 1) as f32;
                let x3 = xb;
                let y3 = y_bottom;
                let y1 = (x as f32 - x0) / dx + y_top;
                let y2 = ((x + 1) as f32 - x0) / dx + y_top;
                if x0 < x1 && x3 > x2 {
                    handle_clipped_edge(buf, 0, x, e, x0, y0, x1, y1);
                    handle_clipped_edge(buf, 0, x, e, x1, y1, x2, y2);
                    handle_clipped_edge(buf, 0, x, e, x2, y2, x3, y3);
                } else if x3 < x1 && x0 > x2 {
                    handle_clipped_edge(buf, 0, x, e, x0, y0, x2, y2);
                    handle_clipped_edge(buf, 0, x, e, x2, y2, x1, y1);
                    handle_clipped_edge(buf, 0, x, e, x1, y1, x3, y3);
                } else if (x0 < x1 && x3 > x1) || (x3 < x1 && x0 > x1) {
                    handle_clipped_edge(buf, 0, x, e, x0, y0, x1, y1);
                    handle_clipped_edge(buf, 0, x, e, x1, y1, x3, y3);
                } else if (x0 < x2 && x3 > x2) || (x3 < x2 && x0 > x2) {
                    handle_clipped_edge(buf, 0, x, e, x0, y0, x2, y2);
                    handle_clipped_edge(buf, 0, x, e, x2, y2, x3, y3);
                } else {
                    handle_clipped_edge(buf, 0, x, e, x0, y0, x3, y3);
                }
            }
        }
    }
}

/// stbtt__rasterize_sorted_edges: `e` sorted, with a sentinel after the last.
fn rasterize_sorted_edges(result: &mut Bitmap, e: &mut [Edge], n: usize, off_x: i32, off_y: i32) {
    let w = result.w.max(0) as usize;
    let mut active: Vec<Active> = Vec::new();
    let mut buf = vec![0f32; w * 2 + 1];
    let fill = w; // scanline2
    let mut y = off_y;
    e[n].y0 = (off_y + result.h) as f32 + 1.0;
    let mut ei = 0usize;
    let mut j = 0;
    while j < result.h {
        let scan_y_top = y as f32 + 0.0;
        let scan_y_bottom = y as f32 + 1.0;
        buf.iter_mut().for_each(|v| *v = 0.0);
        // the edges that end before this scanline's top go
        active.retain(|z| z.ey > scan_y_top);
        // the edges that start before its bottom come in, at the front
        while e[ei].y0 <= scan_y_bottom {
            if e[ei].y0 != e[ei].y1 {
                let mut z = new_active(&e[ei], off_x, scan_y_top);
                if j == 0 && off_y != 0 && z.ey < scan_y_top {
                    // subpixel positioning and float rounding
                    z.ey = scan_y_top;
                }
                active.push(z);
            }
            ei += 1;
        }
        if !active.is_empty() {
            fill_active_edges(&mut buf, fill + 1, result.w, &active, scan_y_top);
        }
        let mut sum = 0f32;
        for i in 0..w {
            sum += buf[fill + i];
            let mut k = buf[i] + sum;
            k = (k as f64).abs() as f32 * 255.0 + 0.5;
            let m = f2i(k).min(255);
            let at = j as usize * result.stride as usize + i;
            if let Some(p) = result.pixels.get_mut(at) {
                *p = m as u8;
            }
        }
        for z in active.iter_mut() {
            z.fx += z.fdx;
        }
        y += 1;
        j += 1;
    }
}

fn less(a: &Edge, b: &Edge) -> bool {
    a.y0 < b.y0
}

fn sort_edges_ins_sort(p: &mut [Edge]) {
    for i in 1..p.len() {
        let t = p[i];
        let mut j = i;
        while j > 0 {
            if !less(&t, &p[j - 1]) {
                break;
            }
            p[j] = p[j - 1];
            j -= 1;
        }
        if i != j {
            p[j] = t;
        }
    }
}

fn sort_edges_quicksort(mut p: &mut [Edge]) {
    // threshold for insertion sort
    while p.len() > 12 {
        let n = p.len();
        // median of three
        let m = n >> 1;
        let c01 = less(&p[0], &p[m]);
        let c12 = less(&p[m], &p[n - 1]);
        if c01 != c12 {
            let c = less(&p[0], &p[n - 1]);
            let z = if c == c12 { 0 } else { n - 1 };
            p.swap(z, m);
        }
        // the median to the front, so it stays put
        p.swap(0, m);
        // partition
        let (mut i, mut j) = (1usize, n - 1);
        loop {
            while less(&p[i], &p[0]) {
                i += 1;
            }
            while less(&p[0], &p[j]) {
                j -= 1;
            }
            if i >= j {
                break;
            }
            p.swap(i, j);
            i += 1;
            j -= 1;
        }
        // recurse on the smaller side, loop on the larger
        if j < n - i {
            sort_edges_quicksort(&mut p[..j]);
            p = &mut p[i..];
        } else {
            sort_edges_quicksort(&mut p[i..]);
            p = &mut p[..j];
        }
    }
}

/// A point of a flattened outline.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[allow(clippy::too_many_arguments)]
fn rasterize_points(result: &mut Bitmap, pts: &[Point], wcount: &[i32], scale_x: f32, scale_y: f32, shift_x: f32, shift_y: f32, off_x: i32, off_y: i32, invert: bool) {
    let y_scale_inv = if invert { -scale_y } else { scale_y };
    let vsubsample = 1.0f32;
    let total: i32 = wcount.iter().sum();
    let mut e: Vec<Edge> = Vec::with_capacity(total.max(0) as usize + 1);
    let mut m = 0usize;
    for &wc in wcount {
        let p = &pts[m..];
        m += wc as usize;
        let mut j = wc - 1;
        let mut k = 0;
        while k < wc {
            let (pj, pk) = (p[j as usize], p[k as usize]);
            if pj.y != pk.y {
                // the edge from j to k
                let mut ed = Edge::default();
                let (mut a, mut b) = (k as usize, j as usize);
                if if invert { pj.y > pk.y } else { pj.y < pk.y } {
                    ed.invert = true;
                    a = j as usize;
                    b = k as usize;
                }
                ed.x0 = p[a].x * scale_x + shift_x;
                ed.y0 = (p[a].y * y_scale_inv + shift_y) * vsubsample;
                ed.x1 = p[b].x * scale_x + shift_x;
                ed.y1 = (p[b].y * y_scale_inv + shift_y) * vsubsample;
                e.push(ed);
            }
            j = k;
            k += 1;
        }
    }
    let n = e.len();
    sort_edges_quicksort(&mut e[..n]);
    sort_edges_ins_sort(&mut e[..n]);
    e.push(Edge::default()); // the sentinel
    rasterize_sorted_edges(result, &mut e, n, off_x, off_y);
}

#[allow(clippy::too_many_arguments)]
fn tesselate_curve(points: &mut Vec<Point>, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, flat2: f32, n: i32) {
    let mx = (x0 + 2.0 * x1 + x2) / 4.0;
    let my = (y0 + 2.0 * y1 + y2) / 4.0;
    let dx = (x0 + x2) / 2.0 - mx;
    let dy = (y0 + y2) / 2.0 - my;
    if n > 16 {
        return;
    }
    if dx * dx + dy * dy > flat2 {
        tesselate_curve(points, x0, y0, (x0 + x1) / 2.0, (y0 + y1) / 2.0, mx, my, flat2, n + 1);
        tesselate_curve(points, mx, my, (x1 + x2) / 2.0, (y1 + y2) / 2.0, x2, y2, flat2, n + 1);
    } else {
        points.push(Point { x: x2, y: y2 });
    }
}

#[allow(clippy::too_many_arguments)]
fn tesselate_cubic(points: &mut Vec<Point>, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32, flat2: f32, n: i32) {
    let (dx0, dy0, dx1, dy1, dx2, dy2) = (x1 - x0, y1 - y0, x2 - x1, y2 - y1, x3 - x2, y3 - y2);
    let (dx, dy) = (x3 - x0, y3 - y0);
    let longlen = (((dx0 * dx0 + dy0 * dy0) as f64).sqrt() + ((dx1 * dx1 + dy1 * dy1) as f64).sqrt() + ((dx2 * dx2 + dy2 * dy2) as f64).sqrt()) as f32;
    let shortlen = ((dx * dx + dy * dy) as f64).sqrt() as f32;
    let flatness_squared = longlen * longlen - shortlen * shortlen;
    if n > 16 {
        return;
    }
    if flatness_squared > flat2 {
        let (x01, y01, x12, y12, x23, y23) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, (x1 + x2) / 2.0, (y1 + y2) / 2.0, (x2 + x3) / 2.0, (y2 + y3) / 2.0);
        let (xa, ya, xb, yb) = ((x01 + x12) / 2.0, (y01 + y12) / 2.0, (x12 + x23) / 2.0, (y12 + y23) / 2.0);
        let (mx, my) = ((xa + xb) / 2.0, (ya + yb) / 2.0);
        tesselate_cubic(points, x0, y0, x01, y01, xa, ya, mx, my, flat2, n + 1);
        tesselate_cubic(points, mx, my, xb, yb, x23, y23, x3, y3, flat2, n + 1);
    } else {
        points.push(Point { x: x3, y: y3 });
    }
}

/// stbtt_FlattenCurves: the outline as polygons, and each contour's point count. Empty
/// when the outline has no move.
pub fn flatten_curves(vertices: &[Vertex], objspace_flatness: f32) -> (Vec<Point>, Vec<i32>) {
    let flat2 = objspace_flatness * objspace_flatness;
    let moves = vertices.iter().filter(|v| v.kind == VMOVE).count();
    if moves == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut lengths = vec![0i32; moves];
    let mut points: Vec<Point> = Vec::new();
    let (mut x, mut y) = (0f32, 0f32);
    let mut n: isize = -1;
    let mut start = 0usize;
    for v in vertices {
        match v.kind {
            VMOVE => {
                if n >= 0 {
                    lengths[n as usize] = (points.len() - start) as i32;
                }
                n += 1;
                start = points.len();
                x = v.x as f32;
                y = v.y as f32;
                points.push(Point { x, y });
            }
            VLINE => {
                x = v.x as f32;
                y = v.y as f32;
                points.push(Point { x, y });
            }
            VCURVE => {
                tesselate_curve(&mut points, x, y, v.cx as f32, v.cy as f32, v.x as f32, v.y as f32, flat2, 0);
                x = v.x as f32;
                y = v.y as f32;
            }
            VCUBIC => {
                tesselate_cubic(&mut points, x, y, v.cx as f32, v.cy as f32, v.cx1 as f32, v.cy1 as f32, v.x as f32, v.y as f32, flat2, 0);
                x = v.x as f32;
                y = v.y as f32;
            }
            _ => {}
        }
    }
    if n >= 0 {
        lengths[n as usize] = (points.len() - start) as i32;
    }
    (points, lengths)
}

/// stbtt_Rasterize: an outline into `result`, every pixel of it written.
#[allow(clippy::too_many_arguments)]
pub fn rasterize(result: &mut Bitmap, flatness_in_pixels: f32, vertices: &[Vertex], scale_x: f32, scale_y: f32, shift_x: f32, shift_y: f32, x_off: i32, y_off: i32, invert: bool) {
    let scale = if scale_x > scale_y { scale_y } else { scale_x };
    let (windings, lengths) = flatten_curves(vertices, flatness_in_pixels / scale);
    if !lengths.is_empty() {
        rasterize_points(result, &windings, &lengths, scale_x, scale_y, shift_x, shift_y, x_off, y_off, invert);
    }
}

const OVER_MASK: usize = 8 - 1; // STBTT_MAX_OVERSAMPLE - 1

fn h_prefilter(pixels: &mut [u8], w: i32, h: i32, stride: i32, kernel_width: u32) {
    let mut buffer = [0u8; 8];
    let safe_w = w - kernel_width as i32;
    for j in 0..h {
        let row = (j * stride) as usize;
        let px = |i: i32| row + i as usize;
        buffer[..kernel_width as usize].fill(0);
        let mut total: u32 = 0;
        let mut i = 0i32;
        while i <= safe_w {
            let p = pixels[px(i)];
            total = total.wrapping_add((p as u32).wrapping_sub(buffer[i as usize & OVER_MASK] as u32));
            buffer[(i as usize + kernel_width as usize) & OVER_MASK] = p;
            pixels[px(i)] = (total / kernel_width) as u8;
            i += 1;
        }
        while i < w {
            total = total.wrapping_sub(buffer[i as usize & OVER_MASK] as u32);
            pixels[px(i)] = (total / kernel_width) as u8;
            i += 1;
        }
    }
}

fn v_prefilter(pixels: &mut [u8], w: i32, h: i32, stride: i32, kernel_width: u32) {
    let mut buffer = [0u8; 8];
    let safe_h = h - kernel_width as i32;
    for j in 0..w {
        let px = |i: i32| (i * stride + j) as usize;
        buffer[..kernel_width as usize].fill(0);
        let mut total: u32 = 0;
        let mut i = 0i32;
        while i <= safe_h {
            let p = pixels[px(i)];
            total = total.wrapping_add((p as u32).wrapping_sub(buffer[i as usize & OVER_MASK] as u32));
            buffer[(i as usize + kernel_width as usize) & OVER_MASK] = p;
            pixels[px(i)] = (total / kernel_width) as u8;
            i += 1;
        }
        while i < h {
            total = total.wrapping_sub(buffer[i as usize & OVER_MASK] as u32);
            pixels[px(i)] = (total / kernel_width) as u8;
            i += 1;
        }
    }
}

/// stbtt__oversample_shift.
pub fn oversample_shift(oversample: i32) -> f32 {
    if oversample == 0 {
        return 0.0;
    }
    -(oversample - 1) as f32 / (2.0 * oversample as f32)
}

impl FontInfo<'_> {
    /// stbtt_MakeGlyphBitmapSubpixel: the glyph into `output` (out_w x out_h, `stride`).
    #[allow(clippy::too_many_arguments)]
    pub fn make_glyph_bitmap_subpixel(&self, output: &mut [u8], out_w: i32, out_h: i32, stride: i32, scale_x: f32, scale_y: f32, shift_x: f32, shift_y: f32, glyph: i32) {
        let vertices = self.glyph_shape(glyph);
        let (ix0, iy0, _, _) = self.glyph_bitmap_box_subpixel(glyph, scale_x, scale_y, shift_x, shift_y);
        if out_w != 0 && out_h != 0 {
            let mut gbm = Bitmap { w: out_w, h: out_h, stride, pixels: output };
            rasterize(&mut gbm, 0.35, &vertices, scale_x, scale_y, shift_x, shift_y, ix0, iy0, true);
        }
    }

    /// stbtt_MakeGlyphBitmapSubpixelPrefilter: as above, then the box filters of the
    /// oversampling; gives the shift (sub_x, sub_y) that undoes their phase.
    #[allow(clippy::too_many_arguments)]
    pub fn make_glyph_bitmap_subpixel_prefilter(&self, output: &mut [u8], out_w: i32, out_h: i32, stride: i32, scale_x: f32, scale_y: f32, shift_x: f32, shift_y: f32, prefilter_x: i32, prefilter_y: i32, glyph: i32) -> (f32, f32) {
        self.make_glyph_bitmap_subpixel(output, out_w - (prefilter_x - 1), out_h - (prefilter_y - 1), stride, scale_x, scale_y, shift_x, shift_y, glyph);
        if prefilter_x > 1 {
            h_prefilter(output, out_w, out_h, stride, prefilter_x as u32);
        }
        if prefilter_y > 1 {
            v_prefilter(output, out_w, out_h, stride, prefilter_y as u32);
        }
        (oversample_shift(prefilter_x), oversample_shift(prefilter_y))
    }

    /// stbtt_GetGlyphBitmapSubpixel: a new bitmap of the glyph, with (w, h, xoff, yoff).
    pub fn glyph_bitmap_subpixel(&self, mut scale_x: f32, mut scale_y: f32, shift_x: f32, shift_y: f32, glyph: i32) -> Option<(Vec<u8>, i32, i32, i32, i32)> {
        let vertices = self.glyph_shape(glyph);
        if scale_x == 0.0 {
            scale_x = scale_y;
        }
        if scale_y == 0.0 {
            if scale_x == 0.0 {
                return None;
            }
            scale_y = scale_x;
        }
        let (ix0, iy0, ix1, iy1) = self.glyph_bitmap_box_subpixel(glyph, scale_x, scale_y, shift_x, shift_y);
        let (w, h) = (ix1 - ix0, iy1 - iy0);
        let mut px = Vec::new();
        if w != 0 && h != 0 {
            px = vec![0u8; (w.max(0) * h.max(0)) as usize];
            let mut gbm = Bitmap { w, h, stride: w, pixels: &mut px };
            rasterize(&mut gbm, 0.35, &vertices, scale_x, scale_y, shift_x, shift_y, ix0, iy0, true);
        }
        Some((px, w, h, ix0, iy0))
    }
}
