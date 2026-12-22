//! HarfBuzz's paint API (hb-paint.h), for colour glyphs: a glyph's paint graph -- COLR v0
//! layers, COLR v1 paints, CBDT/sbix pictures -- walked by HarfBuzz and handed, step by
//! step, to a [`Painter`]. The callbacks HarfBuzz calls are here; what they draw on is the
//! caller's.

use crate::Font;
use core::ffi::{c_int, c_uint, c_void};
use std::cell::Cell;

/// One step of an outline, its numbers in [`Outline::v`]: 2 for a move or a line, 4 for a
/// quadratic (control, end), 6 for a cubic, none for a close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Move,
    Line,
    Quad,
    Cubic,
    Close,
}

/// An outline as it came from the font: commands over a flat list of numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub ops: Vec<Op>,
    pub v: Vec<f32>,
}

/// hb_color_stop_t. `color` is an hb_color_t: BGRA, not premultiplied.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColorStop {
    pub offset: f32,
    pub is_foreground: c_int,
    pub color: u32,
}

/// hb_glyph_extents_t: a picture's box, y up (`height` is negative).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extents {
    pub x_bearing: i32,
    pub y_bearing: i32,
    pub width: i32,
    pub height: i32,
}

pub const EXTEND_PAD: c_int = 0;
pub const EXTEND_REPEAT: c_int = 1;
pub const EXTEND_REFLECT: c_int = 2;

pub const IMAGE_FORMAT_PNG: u32 = crate::tag(b"png ");
pub const IMAGE_FORMAT_BGRA: u32 = crate::tag(b"BGRA");

/// hb_paint_composite_mode_t, in its order.
pub mod mode {
    pub const CLEAR: i32 = 0;
    pub const SRC: i32 = 1;
    pub const DEST: i32 = 2;
    pub const SRC_OVER: i32 = 3;
    pub const DEST_OVER: i32 = 4;
    pub const SRC_IN: i32 = 5;
    pub const DEST_IN: i32 = 6;
    pub const SRC_OUT: i32 = 7;
    pub const DEST_OUT: i32 = 8;
    pub const SRC_ATOP: i32 = 9;
    pub const DEST_ATOP: i32 = 10;
    pub const XOR: i32 = 11;
    pub const PLUS: i32 = 12;
    pub const SCREEN: i32 = 13;
    pub const OVERLAY: i32 = 14;
    pub const DARKEN: i32 = 15;
    pub const LIGHTEN: i32 = 16;
    pub const COLOR_DODGE: i32 = 17;
    pub const COLOR_BURN: i32 = 18;
    pub const HARD_LIGHT: i32 = 19;
    pub const SOFT_LIGHT: i32 = 20;
    pub const DIFFERENCE: i32 = 21;
    pub const EXCLUSION: i32 = 22;
    pub const MULTIPLY: i32 = 23;
    pub const HSL_HUE: i32 = 24;
    pub const HSL_SATURATION: i32 = 25;
    pub const HSL_COLOR: i32 = 26;
    pub const HSL_LUMINOSITY: i32 = 27;
}

/// A gradient's colours, for the length of the callback that hands it over.
pub struct ColorLine(*mut c_void);

impl ColorLine {
    /// The stops and how the line goes on past them (EXTEND_*).
    pub fn stops(&self) -> (Vec<ColorStop>, c_int) {
        // SAFETY: the line is HarfBuzz's own, alive during the callback; the array is as
        // long as the count says.
        unsafe {
            let mut count: c_uint = 0;
            let total = hb_color_line_get_color_stops(self.0, 0, &mut count, core::ptr::null_mut());
            let mut s = vec![ColorStop::default(); total as usize];
            count = total;
            hb_color_line_get_color_stops(self.0, 0, &mut count, s.as_mut_ptr());
            s.truncate(count as usize);
            (s, hb_color_line_get_extend(self.0))
        }
    }
}

/// hb_paint_normalize_color_line: the stops' offsets brought into 0..1; gives the range
/// they were in.
pub fn normalize_color_line(stops: &mut [ColorStop]) -> (f32, f32) {
    let (mut min, mut max) = (0.0f32, 1.0f32);
    // SAFETY: `stops` is `len` long; the two outputs are plain floats.
    unsafe { hb_paint_normalize_color_line(stops.as_mut_ptr(), stops.len() as c_uint, &mut min, &mut max) };
    (min, max)
}

/// hb_paint_reduce_linear_anchors: a linear gradient's three points as the two its colour
/// line runs between.
pub fn reduce_linear_anchors(x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> (f32, f32, f32, f32) {
    let (mut ax, mut ay, mut bx, mut by) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    // SAFETY: plain floats in and out.
    unsafe { hb_paint_reduce_linear_anchors(x0, y0, x1, y1, x2, y2, &mut ax, &mut ay, &mut bx, &mut by) };
    (ax, ay, bx, by)
}

/// What a glyph's paint graph is drawn on. Coordinates are the font's units, under the
/// transforms pushed.
pub trait Painter {
    #[allow(clippy::too_many_arguments)]
    fn push_transform(&mut self, xx: f32, yx: f32, xy: f32, yy: f32, dx: f32, dy: f32);
    fn pop_transform(&mut self);
    /// Clip to an outline (a glyph's, or a path's), in the current transform.
    fn push_clip_outline(&mut self, outline: &Outline);
    fn push_clip_rectangle(&mut self, x0: f32, y0: f32, x1: f32, y1: f32);
    fn pop_clip(&mut self);
    /// Fill the clip with one colour (an hb_color_t; the text's own when `is_foreground`).
    fn color(&mut self, is_foreground: bool, color: u32);
    /// A picture (IMAGE_FORMAT_*); false when it could not be drawn.
    fn image(&mut self, data: &[u8], width: u32, height: u32, format: u32, extents: Option<Extents>) -> bool;
    #[allow(clippy::too_many_arguments)]
    fn linear_gradient(&mut self, line: &ColorLine, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32);
    #[allow(clippy::too_many_arguments)]
    fn radial_gradient(&mut self, line: &ColorLine, x0: f32, y0: f32, r0: f32, x1: f32, y1: f32, r1: f32);
    fn sweep_gradient(&mut self, line: &ColorLine, x0: f32, y0: f32, start_angle: f32, end_angle: f32);
    fn push_group(&mut self);
    /// End the group and compose it onto what is under it (a `mode::*`).
    fn pop_group(&mut self, mode: i32);
}

/// What the callbacks are handed: the painter, and the path a clip is being collected in.
struct Ctx<'a> {
    painter: &'a mut dyn Painter,
    scratch: Outline,
}

type Funcs = c_void;
type Destroy = Option<unsafe extern "C" fn(*mut c_void)>;

unsafe extern "C" {
    fn hb_paint_funcs_create() -> *mut Funcs;
    fn hb_paint_funcs_make_immutable(f: *mut Funcs);
    fn hb_paint_funcs_set_push_transform_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, f32, f32, f32, f32, f32, f32, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_pop_transform_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_push_clip_glyph_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, u32, *mut c_void, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_push_clip_rectangle_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, f32, f32, f32, f32, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_push_clip_path_start_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut *mut c_void, *mut c_void) -> *mut Funcs, user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_push_clip_path_end_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_pop_clip_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_color_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, c_int, u32, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_image_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void, c_uint, c_uint, u32, f32, *mut Extents, *mut c_void) -> c_int, user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_linear_gradient_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void, f32, f32, f32, f32, f32, f32, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_radial_gradient_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void, f32, f32, f32, f32, f32, f32, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_sweep_gradient_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void, f32, f32, f32, f32, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_push_group_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_pop_group_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, c_int, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_paint_funcs_set_custom_palette_color_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, c_uint, *mut u32, *mut c_void) -> c_int, user: *mut c_void, destroy: Destroy);

    fn hb_draw_funcs_create() -> *mut Funcs;
    fn hb_draw_funcs_make_immutable(f: *mut Funcs);
    fn hb_draw_funcs_set_move_to_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void, f32, f32, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_draw_funcs_set_line_to_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void, f32, f32, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_draw_funcs_set_quadratic_to_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void, f32, f32, f32, f32, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_draw_funcs_set_cubic_to_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void, f32, f32, f32, f32, f32, f32, *mut c_void), user: *mut c_void, destroy: Destroy);
    fn hb_draw_funcs_set_close_path_func(f: *mut Funcs, func: unsafe extern "C" fn(*mut Funcs, *mut c_void, *mut c_void, *mut c_void), user: *mut c_void, destroy: Destroy);

    fn hb_font_draw_glyph_or_fail(font: *mut c_void, glyph: u32, dfuncs: *mut Funcs, draw_data: *mut c_void) -> c_int;
    fn hb_font_paint_glyph_or_fail(font: *mut c_void, glyph: u32, pfuncs: *mut Funcs, paint_data: *mut c_void, palette_index: c_uint, foreground: u32) -> c_int;
    fn hb_color_line_get_color_stops(line: *mut c_void, start: c_uint, count: *mut c_uint, stops: *mut ColorStop) -> c_uint;
    fn hb_color_line_get_extend(line: *mut c_void) -> c_int;
    fn hb_paint_normalize_color_line(stops: *mut ColorStop, len: c_uint, min: *mut f32, max: *mut f32);
    #[allow(clippy::too_many_arguments)]
    fn hb_paint_reduce_linear_anchors(x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, xx0: *mut f32, yy0: *mut f32, xx1: *mut f32, yy1: *mut f32);
    fn hb_blob_get_data(blob: *mut c_void, length: *mut c_uint) -> *const u8;
    fn hb_ot_color_has_layers(face: *mut c_void) -> c_int;
    fn hb_ot_color_has_paint(face: *mut c_void) -> c_int;
    fn hb_ot_color_has_png(face: *mut c_void) -> c_int;
}

// ---- the draw callbacks: an outline collected into an Outline ----

/// # Safety
/// `d` is the `&mut Outline` handed to HarfBuzz as draw data.
unsafe fn outline<'a>(d: *mut c_void) -> &'a mut Outline {
    // SAFETY: the caller's contract.
    unsafe { &mut *(d as *mut Outline) }
}

unsafe extern "C" fn d_move(_: *mut Funcs, d: *mut c_void, _: *mut c_void, x: f32, y: f32, _: *mut c_void) {
    // SAFETY: draw data is always an Outline here.
    let p = unsafe { outline(d) };
    p.ops.push(Op::Move);
    p.v.extend_from_slice(&[x, y]);
}
unsafe extern "C" fn d_line(_: *mut Funcs, d: *mut c_void, _: *mut c_void, x: f32, y: f32, _: *mut c_void) {
    // SAFETY: as d_move.
    let p = unsafe { outline(d) };
    p.ops.push(Op::Line);
    p.v.extend_from_slice(&[x, y]);
}
unsafe extern "C" fn d_quad(_: *mut Funcs, d: *mut c_void, _: *mut c_void, cx: f32, cy: f32, x: f32, y: f32, _: *mut c_void) {
    // SAFETY: as d_move.
    let p = unsafe { outline(d) };
    p.ops.push(Op::Quad);
    p.v.extend_from_slice(&[cx, cy, x, y]);
}
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn d_cubic(_: *mut Funcs, d: *mut c_void, _: *mut c_void, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32, _: *mut c_void) {
    // SAFETY: as d_move.
    let p = unsafe { outline(d) };
    p.ops.push(Op::Cubic);
    p.v.extend_from_slice(&[c1x, c1y, c2x, c2y, x, y]);
}
unsafe extern "C" fn d_close(_: *mut Funcs, d: *mut c_void, _: *mut c_void, _: *mut c_void) {
    // SAFETY: as d_move.
    unsafe { outline(d) }.ops.push(Op::Close);
}

thread_local! {
    static DRAW_FUNCS: Cell<*mut Funcs> = const { Cell::new(core::ptr::null_mut()) };
    static PAINT_FUNCS: Cell<*mut Funcs> = const { Cell::new(core::ptr::null_mut()) };
}

fn draw_funcs() -> *mut Funcs {
    DRAW_FUNCS.with(|c| {
        if c.get().is_null() {
            // SAFETY: a new funcs object, given callbacks of the signatures hb-draw.h asks
            // for, then frozen; it lives as long as the thread.
            unsafe {
                let x = hb_draw_funcs_create();
                let n = core::ptr::null_mut();
                hb_draw_funcs_set_move_to_func(x, d_move, n, None);
                hb_draw_funcs_set_line_to_func(x, d_line, n, None);
                hb_draw_funcs_set_quadratic_to_func(x, d_quad, n, None);
                hb_draw_funcs_set_cubic_to_func(x, d_cubic, n, None);
                hb_draw_funcs_set_close_path_func(x, d_close, n, None);
                hb_draw_funcs_make_immutable(x);
                c.set(x);
            }
        }
        c.get()
    })
}

// ---- the paint callbacks: each hands its step to the Painter ----

/// # Safety
/// `d` is the `&mut Ctx` handed to HarfBuzz as paint data.
unsafe fn ctx<'a, 'b>(d: *mut c_void) -> &'a mut Ctx<'b> {
    // SAFETY: the caller's contract.
    unsafe { &mut *(d as *mut Ctx<'b>) }
}

unsafe extern "C" fn cb_push_transform(_: *mut Funcs, d: *mut c_void, xx: f32, yx: f32, xy: f32, yy: f32, dx: f32, dy: f32, _: *mut c_void) {
    // SAFETY: paint data is always a Ctx here (paint_glyph).
    unsafe { ctx(d) }.painter.push_transform(xx, yx, xy, yy, dx, dy);
}
unsafe extern "C" fn cb_pop_transform(_: *mut Funcs, d: *mut c_void, _: *mut c_void) {
    // SAFETY: as cb_push_transform.
    unsafe { ctx(d) }.painter.pop_transform();
}
unsafe extern "C" fn cb_push_clip_glyph(_: *mut Funcs, d: *mut c_void, glyph: u32, font: *mut c_void, _: *mut c_void) {
    let mut p = Outline::default();
    // SAFETY: the font is HarfBuzz's own for this call; the draw data is the Outline the
    // draw callbacks expect.
    unsafe {
        hb_font_draw_glyph_or_fail(font, glyph, draw_funcs(), &mut p as *mut Outline as *mut c_void);
        ctx(d).painter.push_clip_outline(&p);
    }
}
unsafe extern "C" fn cb_push_clip_rectangle(_: *mut Funcs, d: *mut c_void, x0: f32, y0: f32, x1: f32, y1: f32, _: *mut c_void) {
    // SAFETY: as cb_push_transform.
    unsafe { ctx(d) }.painter.push_clip_rectangle(x0, y0, x1, y1);
}
unsafe extern "C" fn cb_clip_path_start(_: *mut Funcs, d: *mut c_void, draw_data: *mut *mut c_void, _: *mut c_void) -> *mut Funcs {
    // SAFETY: as cb_push_transform; the scratch outline stays where it is until
    // cb_clip_path_end, the Ctx outliving the whole paint call.
    unsafe {
        let c = ctx(d);
        c.scratch = Outline::default();
        *draw_data = &mut c.scratch as *mut Outline as *mut c_void;
    }
    draw_funcs()
}
unsafe extern "C" fn cb_clip_path_end(_: *mut Funcs, d: *mut c_void, _: *mut c_void) {
    // SAFETY: as cb_push_transform.
    let c = unsafe { ctx(d) };
    let p = std::mem::take(&mut c.scratch);
    c.painter.push_clip_outline(&p);
}
unsafe extern "C" fn cb_pop_clip(_: *mut Funcs, d: *mut c_void, _: *mut c_void) {
    // SAFETY: as cb_push_transform.
    unsafe { ctx(d) }.painter.pop_clip();
}
unsafe extern "C" fn cb_color(_: *mut Funcs, d: *mut c_void, is_fg: c_int, color: u32, _: *mut c_void) {
    // SAFETY: as cb_push_transform.
    unsafe { ctx(d) }.painter.color(is_fg != 0, color);
}
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn cb_image(_: *mut Funcs, d: *mut c_void, blob: *mut c_void, width: c_uint, height: c_uint, format: u32, _slant: f32, ext: *mut Extents, _: *mut c_void) -> c_int {
    // SAFETY: the blob's data is `len` bytes for the length of the call; `ext` is null
    // or a valid extents.
    unsafe {
        let mut len: c_uint = 0;
        let data = hb_blob_get_data(blob, &mut len);
        let bytes: &[u8] = if data.is_null() { &[] } else { core::slice::from_raw_parts(data, len as usize) };
        let extents = if ext.is_null() { None } else { Some(*ext) };
        ctx(d).painter.image(bytes, width, height, format, extents) as c_int
    }
}
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn cb_linear(_: *mut Funcs, d: *mut c_void, cl: *mut c_void, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, _: *mut c_void) {
    // SAFETY: as cb_push_transform; the colour line is valid during the call.
    unsafe { ctx(d) }.painter.linear_gradient(&ColorLine(cl), x0, y0, x1, y1, x2, y2);
}
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn cb_radial(_: *mut Funcs, d: *mut c_void, cl: *mut c_void, x0: f32, y0: f32, r0: f32, x1: f32, y1: f32, r1: f32, _: *mut c_void) {
    // SAFETY: as cb_linear.
    unsafe { ctx(d) }.painter.radial_gradient(&ColorLine(cl), x0, y0, r0, x1, y1, r1);
}
unsafe extern "C" fn cb_sweep(_: *mut Funcs, d: *mut c_void, cl: *mut c_void, x0: f32, y0: f32, a0: f32, a1: f32, _: *mut c_void) {
    // SAFETY: as cb_linear.
    unsafe { ctx(d) }.painter.sweep_gradient(&ColorLine(cl), x0, y0, a0, a1);
}
unsafe extern "C" fn cb_push_group(_: *mut Funcs, d: *mut c_void, _: *mut c_void) {
    // SAFETY: as cb_push_transform.
    unsafe { ctx(d) }.painter.push_group();
}
unsafe extern "C" fn cb_pop_group(_: *mut Funcs, d: *mut c_void, mode: c_int, _: *mut c_void) {
    // SAFETY: as cb_push_transform.
    unsafe { ctx(d) }.painter.pop_group(mode);
}
unsafe extern "C" fn cb_palette(_: *mut Funcs, _: *mut c_void, _: c_uint, _: *mut u32, _: *mut c_void) -> c_int {
    0
}

fn paint_funcs() -> *mut Funcs {
    PAINT_FUNCS.with(|c| {
        if c.get().is_null() {
            // SAFETY: a new funcs object, given callbacks of the signatures hb-paint.h
            // asks for, then frozen; it lives as long as the thread.
            unsafe {
                let x = hb_paint_funcs_create();
                let n = core::ptr::null_mut();
                hb_paint_funcs_set_push_transform_func(x, cb_push_transform, n, None);
                hb_paint_funcs_set_pop_transform_func(x, cb_pop_transform, n, None);
                hb_paint_funcs_set_push_clip_glyph_func(x, cb_push_clip_glyph, n, None);
                hb_paint_funcs_set_push_clip_rectangle_func(x, cb_push_clip_rectangle, n, None);
                hb_paint_funcs_set_push_clip_path_start_func(x, cb_clip_path_start, n, None);
                hb_paint_funcs_set_push_clip_path_end_func(x, cb_clip_path_end, n, None);
                hb_paint_funcs_set_pop_clip_func(x, cb_pop_clip, n, None);
                hb_paint_funcs_set_color_func(x, cb_color, n, None);
                hb_paint_funcs_set_image_func(x, cb_image, n, None);
                hb_paint_funcs_set_linear_gradient_func(x, cb_linear, n, None);
                hb_paint_funcs_set_radial_gradient_func(x, cb_radial, n, None);
                hb_paint_funcs_set_sweep_gradient_func(x, cb_sweep, n, None);
                hb_paint_funcs_set_push_group_func(x, cb_push_group, n, None);
                hb_paint_funcs_set_pop_group_func(x, cb_pop_group, n, None);
                hb_paint_funcs_set_custom_palette_color_func(x, cb_palette, n, None);
                hb_paint_funcs_make_immutable(x);
                c.set(x);
            }
        }
        c.get()
    })
}

impl Font {
    /// Whether the face has any colour table at all (COLR layers or paints, PNG glyphs).
    pub fn is_colour(&self) -> bool {
        let face = self.raw_face();
        // SAFETY: the face is this font's own.
        unsafe { hb_ot_color_has_layers(face) != 0 || hb_ot_color_has_paint(face) != 0 || hb_ot_color_has_png(face) != 0 }
    }

    /// Walks glyph `glyph`'s paint graph through `painter`, in palette `palette` with
    /// `foreground` (an hb_color_t) as the text's colour. False when the glyph has no
    /// colour form.
    pub fn paint_glyph(&self, glyph: u32, painter: &mut dyn Painter, palette: u32, foreground: u32) -> bool {
        let mut c = Ctx { painter, scratch: Outline::default() };
        // SAFETY: the paint data is the Ctx every callback expects, alive for the call.
        unsafe { hb_font_paint_glyph_or_fail(self.raw(), glyph, paint_funcs(), &mut c as *mut Ctx as *mut c_void, palette, foreground) != 0 }
    }
}
