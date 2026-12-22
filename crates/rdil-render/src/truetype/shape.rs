//! Glyph outlines (stb_truetype 1683..2312): TrueType glyf (simple and compound) and CFF
//! Type 2 charstrings.

use super::{Buf, FontInfo, VCUBIC, VCURVE, VLINE, VMOVE, Vertex, byte, f2i, short, ushort};

fn setvertex(v: &mut Vertex, kind: u8, x: i32, y: i32, cx: i32, cy: i32) {
    v.kind = kind;
    v.x = x as i16;
    v.y = y as i16;
    v.cx = cx as i16;
    v.cy = cy as i16;
}

/// A vertex written at `n` of `v`, as stb writes into its array (grown if a bad font runs
/// past stb's bound, which would overrun stb's buffer).
fn put(v: &mut Vec<Vertex>, n: &mut usize, kind: u8, x: i32, y: i32, cx: i32, cy: i32) {
    if *n >= v.len() {
        v.resize(*n + 1, Vertex::default());
    }
    setvertex(&mut v[*n], kind, x, y, cx, cy);
    *n += 1;
}

#[allow(clippy::too_many_arguments)]
fn close_shape(v: &mut Vec<Vertex>, n: &mut usize, was_off: bool, start_off: bool, sx: i32, sy: i32, scx: i32, scy: i32, cx: i32, cy: i32) {
    if start_off {
        if was_off {
            put(v, n, VCURVE, (cx + scx) >> 1, (cy + scy) >> 1, cx, cy);
        }
        put(v, n, VCURVE, sx, sy, scx, scy);
    } else if was_off {
        put(v, n, VCURVE, sx, sy, cx, cy);
    } else {
        put(v, n, VLINE, sx, sy, 0, 0);
    }
}

/// The context a charstring is run with: counting the bounds or writing vertices.
#[derive(Default)]
struct CsCtx {
    bounds: bool,
    started: bool,
    first_x: f32,
    first_y: f32,
    x: f32,
    y: f32,
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
    vertices: Vec<Vertex>,
    num_vertices: i32,
}

impl CsCtx {
    fn track_vertex(&mut self, x: i32, y: i32) {
        if x > self.max_x || !self.started {
            self.max_x = x;
        }
        if y > self.max_y || !self.started {
            self.max_y = y;
        }
        if x < self.min_x || !self.started {
            self.min_x = x;
        }
        if y < self.min_y || !self.started {
            self.min_y = y;
        }
        self.started = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn v(&mut self, kind: u8, x: i32, y: i32, cx: i32, cy: i32, cx1: i32, cy1: i32) {
        if self.bounds {
            self.track_vertex(x, y);
            if kind == VCUBIC {
                self.track_vertex(cx, cy);
                self.track_vertex(cx1, cy1);
            }
        } else {
            let mut vx = Vertex::default();
            setvertex(&mut vx, kind, x, y, cx, cy);
            vx.cx1 = cx1 as i16;
            vx.cy1 = cy1 as i16;
            self.vertices.push(vx);
        }
        self.num_vertices += 1;
    }

    fn close_shape(&mut self) {
        if self.first_x != self.x || self.first_y != self.y {
            self.v(VLINE, f2i(self.first_x), f2i(self.first_y), 0, 0, 0, 0);
        }
    }

    fn rmove_to(&mut self, dx: f32, dy: f32) {
        self.close_shape();
        self.x += dx;
        self.first_x = self.x;
        self.y += dy;
        self.first_y = self.y;
        self.v(VMOVE, f2i(self.x), f2i(self.y), 0, 0, 0, 0);
    }

    fn rline_to(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        self.v(VLINE, f2i(self.x), f2i(self.y), 0, 0, 0, 0);
    }

    #[allow(clippy::too_many_arguments)]
    fn rccurve_to(&mut self, dx1: f32, dy1: f32, dx2: f32, dy2: f32, dx3: f32, dy3: f32) {
        let cx1 = self.x + dx1;
        let cy1 = self.y + dy1;
        let cx2 = cx1 + dx2;
        let cy2 = cy1 + dy2;
        self.x = cx2 + dx3;
        self.y = cy2 + dy3;
        self.v(VCUBIC, f2i(self.x), f2i(self.y), f2i(cx1), f2i(cy1), f2i(cx2), f2i(cy2));
    }
}

fn get_subr(d: &[u8], mut idx: Buf, mut n: i32) -> Buf {
    let count = idx.cff_index_count(d);
    let bias = if count >= 33900 {
        32768
    } else if count >= 1240 {
        1131
    } else {
        107
    };
    n = n.wrapping_add(bias);
    if n < 0 || n >= count {
        return Buf::empty();
    }
    idx.cff_index_get(d, n)
}

impl FontInfo<'_> {
    fn cid_get_glyph_subrs(&self, glyph: i32) -> Buf {
        let d = self.data;
        let mut fdselect = self.fdselect;
        let mut fdselector = -1;
        fdselect.seek(0);
        let fmt = fdselect.get8(d);
        if fmt == 0 {
            fdselect.skip(glyph);
            fdselector = fdselect.get8(d) as i32;
        } else if fmt == 3 {
            let nranges = fdselect.get16(d) as i32;
            let mut start = fdselect.get16(d) as i32;
            for _ in 0..nranges {
                let v = fdselect.get8(d) as i32;
                let end = fdselect.get16(d) as i32;
                if glyph >= start && glyph < end {
                    fdselector = v;
                    break;
                }
                start = end;
            }
        }
        if fdselector == -1 {
            return Buf::empty();
        }
        super::get_subrs(d, self.cff, self.fontdicts.cff_index_get(d, fdselector))
    }

    /// stbtt__run_charstring: false where stb's STBTT__CSERR returns 0.
    fn run_charstring(&self, glyph: i32, c: &mut CsCtx) -> bool {
        let d = self.data;
        let (mut in_header, mut maskbits, mut subr_stack_height, mut sp) = (true, 0i32, 0usize, 0usize);
        let mut has_subrs = false;
        let mut s = [0f32; 48];
        let mut subr_stack = [Buf::empty(); 10];
        let mut subrs = self.subrs;
        let mut b = self.charstrings.cff_index_get(d, glyph);
        while b.cursor < b.size {
            let mut i = 0usize;
            let mut clear_stack = true;
            let b0 = b.get8(d);
            match b0 {
                0x13 | 0x14 => {
                    // hintmask, cntrmask
                    if in_header {
                        maskbits += (sp / 2) as i32; // implicit "vstem"
                    }
                    in_header = false;
                    b.skip((maskbits + 7) / 8);
                }
                0x01 | 0x03 | 0x12 | 0x17 => maskbits += (sp / 2) as i32,
                0x15 => {
                    in_header = false;
                    if sp < 2 {
                        return false;
                    }
                    c.rmove_to(s[sp - 2], s[sp - 1]);
                }
                0x04 => {
                    in_header = false;
                    if sp < 1 {
                        return false;
                    }
                    c.rmove_to(0.0, s[sp - 1]);
                }
                0x16 => {
                    in_header = false;
                    if sp < 1 {
                        return false;
                    }
                    c.rmove_to(s[sp - 1], 0.0);
                }
                0x05 => {
                    if sp < 2 {
                        return false;
                    }
                    while i + 1 < sp {
                        c.rline_to(s[i], s[i + 1]);
                        i += 2;
                    }
                }
                // hlineto / vlineto alternate, starting from a different place
                0x06 | 0x07 => {
                    if sp < 1 {
                        return false;
                    }
                    let mut vertical = b0 == 0x07;
                    while i < sp {
                        if vertical {
                            c.rline_to(0.0, s[i]);
                        } else {
                            c.rline_to(s[i], 0.0);
                        }
                        i += 1;
                        vertical = !vertical;
                    }
                }
                // vhcurveto / hvcurveto, the same
                0x1E | 0x1F => {
                    if sp < 4 {
                        return false;
                    }
                    let mut h = b0 == 0x1F;
                    while i + 3 < sp {
                        let last = if sp - i == 5 { s[i + 4] } else { 0.0 };
                        if h {
                            c.rccurve_to(s[i], 0.0, s[i + 1], s[i + 2], last, s[i + 3]);
                        } else {
                            c.rccurve_to(0.0, s[i], s[i + 1], s[i + 2], s[i + 3], last);
                        }
                        i += 4;
                        h = !h;
                    }
                }
                0x08 => {
                    if sp < 6 {
                        return false;
                    }
                    while i + 5 < sp {
                        c.rccurve_to(s[i], s[i + 1], s[i + 2], s[i + 3], s[i + 4], s[i + 5]);
                        i += 6;
                    }
                }
                0x18 => {
                    // rcurveline
                    if sp < 8 {
                        return false;
                    }
                    while i + 5 < sp - 2 {
                        c.rccurve_to(s[i], s[i + 1], s[i + 2], s[i + 3], s[i + 4], s[i + 5]);
                        i += 6;
                    }
                    if i + 1 >= sp {
                        return false;
                    }
                    c.rline_to(s[i], s[i + 1]);
                }
                0x19 => {
                    // rlinecurve
                    if sp < 8 {
                        return false;
                    }
                    while i + 1 < sp - 6 {
                        c.rline_to(s[i], s[i + 1]);
                        i += 2;
                    }
                    if i + 5 >= sp {
                        return false;
                    }
                    c.rccurve_to(s[i], s[i + 1], s[i + 2], s[i + 3], s[i + 4], s[i + 5]);
                }
                0x1A | 0x1B => {
                    // vvcurveto, hhcurveto
                    if sp < 4 {
                        return false;
                    }
                    let mut f = 0.0f32;
                    if sp & 1 != 0 {
                        f = s[i];
                        i += 1;
                    }
                    while i + 3 < sp {
                        if b0 == 0x1B {
                            c.rccurve_to(s[i], f, s[i + 1], s[i + 2], s[i + 3], 0.0);
                        } else {
                            c.rccurve_to(f, s[i], s[i + 1], s[i + 2], 0.0, s[i + 3]);
                        }
                        f = 0.0;
                        i += 4;
                    }
                }
                0x0A | 0x1D => {
                    // callsubr (falls through to) callgsubr
                    if b0 == 0x0A && !has_subrs {
                        if self.fdselect.size != 0 {
                            subrs = self.cid_get_glyph_subrs(glyph);
                        }
                        has_subrs = true;
                    }
                    if sp < 1 {
                        return false;
                    }
                    sp -= 1;
                    let v = f2i(s[sp]);
                    if subr_stack_height >= 10 {
                        return false;
                    }
                    subr_stack[subr_stack_height] = b;
                    subr_stack_height += 1;
                    b = get_subr(d, if b0 == 0x0A { subrs } else { self.gsubrs }, v);
                    if b.size == 0 {
                        return false;
                    }
                    b.cursor = 0;
                    clear_stack = false;
                }
                0x0B => {
                    if subr_stack_height == 0 {
                        return false;
                    }
                    subr_stack_height -= 1;
                    b = subr_stack[subr_stack_height];
                    clear_stack = false;
                }
                0x0E => {
                    c.close_shape();
                    return true;
                }
                0x0C => {
                    // two-byte escape; the flexes always draw beziers
                    let b1 = b.get8(d);
                    match b1 {
                        0x22 => {
                            if sp < 7 {
                                return false;
                            }
                            let (dx1, dx2, dy2, dx3, dx4, dx5, dx6) = (s[0], s[1], s[2], s[3], s[4], s[5], s[6]);
                            c.rccurve_to(dx1, 0.0, dx2, dy2, dx3, 0.0);
                            c.rccurve_to(dx4, 0.0, dx5, -dy2, dx6, 0.0);
                        }
                        0x23 => {
                            if sp < 13 {
                                return false;
                            }
                            c.rccurve_to(s[0], s[1], s[2], s[3], s[4], s[5]);
                            c.rccurve_to(s[6], s[7], s[8], s[9], s[10], s[11]);
                        }
                        0x24 => {
                            if sp < 9 {
                                return false;
                            }
                            let (dx1, dy1, dx2, dy2, dx3, dx4, dx5, dy5, dx6) = (s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], s[8]);
                            c.rccurve_to(dx1, dy1, dx2, dy2, dx3, 0.0);
                            c.rccurve_to(dx4, 0.0, dx5, dy5, dx6, -(dy1 + dy2 + dy5));
                        }
                        0x25 => {
                            if sp < 11 {
                                return false;
                            }
                            let (dx1, dy1, dx2, dy2, dx3, dy3, dx4, dy4, dx5, dy5) = (s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], s[8], s[9]);
                            let (mut dx6, mut dy6) = (s[10], s[10]);
                            let dx = dx1 + dx2 + dx3 + dx4 + dx5;
                            let dy = dy1 + dy2 + dy3 + dy4 + dy5;
                            if (dx as f64).abs() > (dy as f64).abs() {
                                dy6 = -dy;
                            } else {
                                dx6 = -dx;
                            }
                            c.rccurve_to(dx1, dy1, dx2, dy2, dx3, dy3);
                            c.rccurve_to(dx4, dy4, dx5, dy5, dx6, dy6);
                        }
                        _ => return false,
                    }
                }
                _ => {
                    if b0 != 255 && b0 != 28 && b0 < 32 {
                        return false; // reserved operator
                    }
                    // push immediate
                    let f = if b0 == 255 {
                        b.get32(d) as i32 as f32 / 65536.0
                    } else {
                        b.skip(-1);
                        b.cff_int(d) as i16 as f32
                    };
                    if sp >= 48 {
                        return false;
                    }
                    s[sp] = f;
                    sp += 1;
                    clear_stack = false;
                }
            }
            if clear_stack {
                sp = 0;
            }
        }
        false // no endchar
    }

    /// stbtt__GetGlyphInfoT2: (vertex count, (x0, y0, x1, y1)), zeros when it fails.
    pub(crate) fn glyph_info_t2(&self, glyph: i32) -> (i32, (i32, i32, i32, i32)) {
        let mut c = CsCtx { bounds: true, ..CsCtx::default() };
        if self.run_charstring(glyph, &mut c) { (c.num_vertices, (c.min_x, c.min_y, c.max_x, c.max_y)) } else { (0, (0, 0, 0, 0)) }
    }

    fn glyph_shape_t2(&self, glyph: i32) -> Vec<Vertex> {
        // stb runs it twice, to count then to write; one run writing is the same
        let mut count = CsCtx { bounds: true, ..CsCtx::default() };
        if self.run_charstring(glyph, &mut count) {
            let mut out = CsCtx { vertices: Vec::with_capacity(count.num_vertices.max(0) as usize), ..CsCtx::default() };
            if self.run_charstring(glyph, &mut out) {
                return out.vertices;
            }
        }
        Vec::new()
    }

    fn glyph_shape_tt(&self, glyph: i32) -> Vec<Vertex> {
        let d = self.data;
        let g = self.glyf_offset(glyph);
        if g < 0 {
            return Vec::new();
        }
        let g = g as i64;
        let number_of_contours = short(d, g) as i32;
        if number_of_contours > 0 {
            let end_pts = g + 10;
            let ins = ushort(d, g + 10 + number_of_contours as i64 * 2) as i64;
            let mut points = g + 10 + number_of_contours as i64 * 2 + 2 + ins;
            let n = 1 + ushort(d, end_pts + number_of_contours as i64 * 2 - 2) as usize;
            let m = n + 2 * number_of_contours as usize; // a loose bound
            let mut v = vec![Vertex::default(); m];
            let off = m - n; // the uninterpreted data, at the end
            let (mut flags, mut flagcount) = (0u8, 0u8);
            for i in 0..n {
                if flagcount == 0 {
                    flags = byte(d, points);
                    points += 1;
                    if flags & 8 != 0 {
                        flagcount = byte(d, points);
                        points += 1;
                    }
                } else {
                    flagcount -= 1;
                }
                v[off + i].kind = flags;
            }
            // x coordinates
            let mut x: i32 = 0;
            for i in 0..n {
                let flags = v[off + i].kind;
                if flags & 2 != 0 {
                    let dx = byte(d, points) as i16 as i32;
                    points += 1;
                    x += if flags & 16 != 0 { dx } else { -dx };
                } else if flags & 16 == 0 {
                    x += (byte(d, points) as i32 * 256 + byte(d, points + 1) as i32) as i16 as i32;
                    points += 2;
                }
                v[off + i].x = x as i16;
            }
            // y coordinates
            let mut y: i32 = 0;
            for i in 0..n {
                let flags = v[off + i].kind;
                if flags & 4 != 0 {
                    let dy = byte(d, points) as i16 as i32;
                    points += 1;
                    y += if flags & 32 != 0 { dy } else { -dy };
                } else if flags & 32 == 0 {
                    y += (byte(d, points) as i32 * 256 + byte(d, points + 1) as i32) as i16 as i32;
                    points += 2;
                }
                v[off + i].y = y as i16;
            }
            // to our format, written from the front over what was read
            let mut nv = 0usize;
            let (mut sx, mut sy, mut cx, mut cy, mut scx, mut scy) = (0i32, 0i32, 0i32, 0i32, 0i32, 0i32);
            let (mut was_off, mut start_off) = (false, false);
            let mut next_move = 0usize;
            let mut j = 0i64;
            let at = |v: &Vec<Vertex>, k: usize| v.get(k).copied().unwrap_or_default();
            let mut i = 0usize;
            while i < n {
                let p = at(&v, off + i);
                let flags = p.kind;
                let (x, y) = (p.x as i32, p.y as i32);
                if next_move == i {
                    if i != 0 {
                        close_shape(&mut v, &mut nv, was_off, start_off, sx, sy, scx, scy, cx, cy);
                    }
                    start_off = flags & 1 == 0;
                    if start_off {
                        // an off-curve start: find a point on the curve to start from, and
                        // keep the off point for when the contour wraps around
                        scx = x;
                        scy = y;
                        let q = at(&v, off + i + 1);
                        if q.kind & 1 == 0 {
                            sx = (x + q.x as i32) >> 1;
                            sy = (y + q.y as i32) >> 1;
                        } else {
                            sx = q.x as i32;
                            sy = q.y as i32;
                            i += 1; // point i+1 is the start: skip it
                        }
                    } else {
                        sx = x;
                        sy = y;
                    }
                    put(&mut v, &mut nv, VMOVE, sx, sy, 0, 0);
                    was_off = false;
                    next_move = 1 + ushort(d, end_pts + j * 2) as usize;
                    j += 1;
                } else if flags & 1 == 0 {
                    // a curve: two off points in a row have an on point between them
                    if was_off {
                        put(&mut v, &mut nv, VCURVE, (cx + x) >> 1, (cy + y) >> 1, cx, cy);
                    }
                    cx = x;
                    cy = y;
                    was_off = true;
                } else {
                    if was_off {
                        put(&mut v, &mut nv, VCURVE, x, y, cx, cy);
                    } else {
                        put(&mut v, &mut nv, VLINE, x, y, 0, 0);
                    }
                    was_off = false;
                }
                i += 1;
            }
            close_shape(&mut v, &mut nv, was_off, start_off, sx, sy, scx, scy, cx, cy);
            v.truncate(nv);
            v
        } else if number_of_contours < 0 {
            // compound shapes
            let mut out: Vec<Vertex> = Vec::new();
            let mut comp = g + 10;
            loop {
                let mut mtx = [1f32, 0.0, 0.0, 1.0, 0.0, 0.0];
                let flags = short(d, comp) as u16;
                comp += 2;
                let gidx = short(d, comp) as u16;
                comp += 2;
                if flags & 2 != 0 {
                    if flags & 1 != 0 {
                        mtx[4] = short(d, comp) as f32;
                        comp += 2;
                        mtx[5] = short(d, comp) as f32;
                        comp += 2;
                    } else {
                        mtx[4] = byte(d, comp) as i8 as f32;
                        comp += 1;
                        mtx[5] = byte(d, comp) as i8 as f32;
                        comp += 1;
                    }
                }
                if flags & (1 << 3) != 0 {
                    mtx[0] = short(d, comp) as f32 / 16384.0;
                    mtx[3] = mtx[0];
                    comp += 2;
                    mtx[1] = 0.0;
                    mtx[2] = 0.0;
                } else if flags & (1 << 6) != 0 {
                    mtx[0] = short(d, comp) as f32 / 16384.0;
                    comp += 2;
                    mtx[1] = 0.0;
                    mtx[2] = 0.0;
                    mtx[3] = short(d, comp) as f32 / 16384.0;
                    comp += 2;
                } else if flags & (1 << 7) != 0 {
                    for m in mtx.iter_mut().take(4) {
                        *m = short(d, comp) as f32 / 16384.0;
                        comp += 2;
                    }
                }
                // the transformation's scales
                let m = ((mtx[0] * mtx[0] + mtx[1] * mtx[1]) as f64).sqrt() as f32;
                let n = ((mtx[2] * mtx[2] + mtx[3] * mtx[3]) as f64).sqrt() as f32;
                let mut comp_verts = self.glyph_shape(gidx as i32);
                if !comp_verts.is_empty() {
                    for p in comp_verts.iter_mut() {
                        let (x, y) = (p.x as f32, p.y as f32);
                        p.x = f2i(m * (mtx[0] * x + mtx[2] * y + mtx[4])) as i16;
                        p.y = f2i(n * (mtx[1] * x + mtx[3] * y + mtx[5])) as i16;
                        let (x, y) = (p.cx as f32, p.cy as f32);
                        p.cx = f2i(m * (mtx[0] * x + mtx[2] * y + mtx[4])) as i16;
                        p.cy = f2i(n * (mtx[1] * x + mtx[3] * y + mtx[5])) as i16;
                    }
                    out.extend_from_slice(&comp_verts);
                }
                if flags & (1 << 5) == 0 {
                    break;
                }
            }
            out
        } else {
            Vec::new()
        }
    }

    /// stbtt_GetGlyphShape: the glyph's outline in font units, empty when it has none.
    pub fn glyph_shape(&self, glyph: i32) -> Vec<Vertex> {
        if self.cff.size == 0 { self.glyph_shape_tt(glyph) } else { self.glyph_shape_t2(glyph) }
    }
}
