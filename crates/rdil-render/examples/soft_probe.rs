//! rdil's side of the software renderer's parity check (tools/soft-parity/run.ps1): the
//! sheet DIL's tools/soft/soft_probe.cpp draws, call for call, through rdil-render's
//! DrawList in item mode and gpu/soft.rs. It writes the frame as raw premultiplied RGBA
//! (`sheet.rgba`, 640 x 520), which the script holds against DIL's, and checks what must
//! hold whatever the pixels are: a frame drawn in bands is the frame drawn whole.
//!
//!     cargo run -p rdil-render --features soft --example soft_probe -- <out dir>

use rdil_render::draw::*;
use rdil_render::gpu::{self, Format, soft};
use rdil_render::path::*;

const W: i32 = 640;
const H: i32 = 520;

struct Tex {
    checker: TextureId,
    glyph: TextureId,
}

fn make_textures() -> Tex {
    let white = gpu::create_texture(4, 4, Format::R8, Some(&[255u8; 16]));
    set_draw_shared(|d| {
        d.white_tex = white;
        d.white_uv = Vec2::new(0.5, 0.5);
    });
    let mut px = vec![0u8; 32 * 32 * 4];
    for y in 0..32usize {
        for x in 0..32usize {
            let on = ((x / 8) + (y / 8)) & 1 == 1;
            let p = &mut px[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
            p.copy_from_slice(&[if on { 230 } else { 40 }, if on { 120 } else { 90 }, if on { 40 } else { 200 }, 255]);
        }
    }
    let checker = gpu::create_texture(32, 32, Format::Rgba8, Some(&px));
    // a glyph of a kind: a ring, as coverage
    let mut g = vec![0u8; 24 * 24];
    for y in 0..24usize {
        for x in 0..24usize {
            let (dx, dy) = (x as f32 + 0.5 - 12.0, y as f32 + 0.5 - 12.0);
            let d = (dx * dx + dy * dy).sqrt();
            let k = (1.5 - (d - 8.0).abs()).clamp(0.0, 1.0);
            g[y * 24 + x] = (k * 255.0 + 0.5) as u8;
        }
    }
    let glyph = gpu::create_texture(24, 24, Format::R8, Some(&g));
    Tex { checker, glyph }
}

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}
fn all(r: f32) -> Corners {
    Corners { tl: r, tr: r, br: r, bl: r }
}
fn none() -> Corners {
    all(0.0)
}

fn label_row(dl: &mut DrawList, y: f32) {
    dl.add_rect_filled(v(0.0, y), v(W as f32, y + 1.0), 0x2200_0000, none(), Flush::default());
}

fn glyph_at(dl: &mut DrawList, a: Vec2, b: Vec2, col: u32) {
    dl.prim_begin();
    dl.prim_rect_uv(a, b, v(0.0, 0.0), v(1.0, 1.0), col);
    dl.prim_end();
}

fn draw_cell(dl: &mut DrawList, t: &Tex) {
    dl.add_rect_filled(v(0.0, 0.0), v(90.0, 60.0), 0xFFF4_E8D8, all(8.0), Flush::default());
    dl.add_rect_bordered(v(6.0, 6.0), v(84.0, 54.0), all(6.0), 2.0, 0xFFFF_FFFF, 0xFF3A_7BD5);
    dl.push_texture(t.glyph);
    glyph_at(dl, v(12.0, 18.0), v(36.0, 42.0), 0xFF20_2020);
    dl.pop_texture();
    let zig = [v(44.0, 44.0), v(54.0, 18.0), v(64.0, 44.0), v(76.0, 18.0)];
    dl.add_polyline(&zig, 0xFF2E_9E4F, false, 3.0);
}

fn build(dl: &mut DrawList, t: &Tex) {
    dl.begin(ClipRect::new(0.0, 0.0, W as f32, H as f32));
    let f = Flush::default();

    // row 1: plain rectangles, hard-edged; thin ones on whole pixels
    dl.add_rect_filled(v(10.0, 10.0), v(90.0, 60.0), 0xFF3A_7BD5, none(), f);
    dl.add_rect_filled(v(50.0, 30.0), v(130.0, 80.0), 0x80D5_3A5B, none(), f);
    dl.add_rect_filled(v(140.3, 10.0), v(141.55, 80.0), 0xFF00_0000, none(), f);
    dl.add_rect_filled(v(150.0, 20.4), v(230.0, 21.9), 0xFF00_0000, none(), f);
    dl.add_rect(v(150.0, 30.0), v(230.0, 80.0), 0xFF1B_8F3A, none(), 1.0);
    dl.add_line(v(240.0, 10.0), v(320.0, 80.0), 0xFFAA_3300, 2.0);
    dl.add_circle_filled(v(370.0, 45.0), 34.0, 0xFF9B_59B6, 0);
    dl.add_triangle_filled(v(420.0, 80.0), v(460.0, 10.0), v(500.0, 80.0), 0xC0E6_7E22);
    let star = [v(520.0, 20.0), v(560.0, 70.0), v(600.0, 20.0), v(620.0, 60.0), v(560.0, 80.0), v(520.0, 60.0)];
    dl.add_polyline(&star, 0xFF2C_3E50, true, 4.0);
    label_row(dl, 92.0);

    // row 2: rounded, bordered, gradient
    dl.add_rect_filled(v(10.0, 105.0), v(110.0, 175.0), 0xFF16_A085, all(14.0), f);
    dl.add_rect_filled(v(120.0, 105.0), v(220.0, 175.0), 0xFFE7_4C3C, all(35.0), f);
    dl.add_rect_filled(v(230.0, 105.0), v(330.0, 175.0), 0xFF34_495E, Corners { tl: 4.0, tr: 24.0, br: 4.0, bl: 24.0 }, f);
    dl.add_rect_bordered(v(340.0, 105.0), v(440.0, 175.0), all(12.0), 4.0, 0xFFFD_F2E9, 0xFFD3_5400);
    dl.add_rect_bordered(v(450.0, 105.0), v(550.0, 175.0), all(20.0), 1.0, 0, 0xFF29_80B9);
    let stops = [GradientStop { at: 0.0, col: 0xFF34_98DB }, GradientStop { at: 0.5, col: 0xFFF1_C40F }, GradientStop { at: 1.0, col: 0x00E7_4C3C }];
    let mut g = Gradient { stops: &stops, angle: 90.0 };
    dl.add_rect_gradient(v(560.0, 105.0), v(630.0, 175.0), &g, all(10.0));
    label_row(dl, 187.0);

    // row 3: the same under transforms
    dl.push_transform(&Mat2D::around(v(60.0, 235.0), &Mat2D::rotation(20.0)));
    dl.add_rect_filled(v(20.0, 210.0), v(100.0, 260.0), 0xFF8E_44AD, none(), f);
    dl.pop_transform();
    dl.push_transform(&Mat2D::around(v(170.0, 235.0), &Mat2D::rotation(-12.0)));
    dl.add_rect_filled(v(130.0, 210.0), v(210.0, 260.0), 0xFF27_AE60, all(12.0), f);
    dl.add_rect(v(130.0, 210.0), v(210.0, 260.0), 0xFF14_5A32, all(12.0), 2.0);
    dl.pop_transform();
    dl.push_transform(&(Mat2D::translate(240.0, 200.0) * Mat2D::scaling(1.5, 1.5)));
    dl.add_rect_bordered(v(0.0, 0.0), v(60.0, 44.0), all(8.0), 2.0, 0xFFFF_FFFF, 0xFFC0_392B);
    dl.pop_transform();
    dl.push_transform(&Mat2D::around(v(390.0, 235.0), &Mat2D::rotation(90.0)));
    dl.add_rect_filled(v(350.0, 220.0), v(430.0, 250.0), 0xFF2C_3E50, none(), f);
    dl.pop_transform();
    g.angle = 0.0;
    dl.push_transform(&Mat2D::around(v(480.0, 235.0), &Mat2D::rotation(30.0)));
    dl.add_rect_gradient(v(450.0, 210.0), v(510.0, 260.0), &g, all(6.0));
    dl.pop_transform();
    dl.push_opacity(0.4);
    dl.add_rect_filled(v(540.0, 205.0), v(630.0, 265.0), 0xFF00_0000, all(10.0), f);
    dl.pop_opacity();
    label_row(dl, 277.0);

    // row 4: pictures and glyphs; one to one, scaled, turned, clipped
    let (u0, u1, white) = (v(0.0, 0.0), v(1.0, 1.0), 0xFFFF_FFFFu32);
    dl.add_image(t.checker, v(10.0, 290.0), v(42.0, 322.0), u0, u1, white);
    dl.add_image(t.checker, v(52.0, 290.0), v(132.0, 370.0), u0, u1, white);
    dl.set_sampler(Sampler::Nearest);
    dl.add_image(t.checker, v(142.0, 290.0), v(222.0, 370.0), u0, u1, white);
    dl.set_sampler(Sampler::Linear);
    dl.add_image(t.checker, v(232.0, 290.0), v(312.0, 370.0), u0, u1, 0x80FF_FFFF);
    dl.push_texture(t.glyph);
    for i in 0..4 {
        let x = 322.0 + i as f32 * 26.0;
        glyph_at(dl, v(x, 290.0), v(x + 24.0, 314.0), if i & 1 == 1 { 0xFFC0_392B } else { 0xFF00_0000 });
    }
    glyph_at(dl, v(322.3, 320.6), v(370.3, 368.6), 0xFF1F_618D);
    dl.pop_texture();
    dl.push_transform(&Mat2D::around(v(470.0, 330.0), &Mat2D::rotation(25.0)));
    dl.add_image(t.checker, v(440.0, 300.0), v(500.0, 360.0), u0, u1, white);
    dl.pop_transform();
    dl.push_clip(ClipRect::new(530.0, 300.0, 600.0, 350.0), true);
    dl.add_circle_filled(v(560.0, 330.0), 50.0, 0xFF1A_BC9C, 0);
    dl.pop_clip();
    label_row(dl, 382.0);

    // row 5: layers. Group opacity, a blur, a shadow, a turned layer.
    {
        let p = dl.begin_layer(ClipRect::new(10.0, 395.0, 110.0, 495.0), 0, 0, false, false, LayerKey::NONE);
        dl.add_rect_filled(v(20.0, 405.0), v(80.0, 465.0), 0xFFE7_4C3C, all(8.0), f);
        dl.add_rect_filled(v(50.0, 435.0), v(100.0, 485.0), 0xFF34_98DB, all(8.0), f);
        dl.end_layer(p, &EffectParams::default(), 0.5, None, None);
    }
    {
        let p = dl.begin_layer(ClipRect::new(120.0, 395.0, 240.0, 505.0), 0, 0, false, false, LayerKey::NONE);
        dl.add_rect_filled(v(140.0, 415.0), v(220.0, 475.0), 0xFF2E_CC71, all(10.0), f);
        dl.add_circle_filled(v(180.0, 445.0), 14.0, 0xFFFF_FFFF, 0);
        let fx = EffectParams { kind: EffectKind::Blur, radius: 6.0, ..EffectParams::default() };
        dl.end_layer(p, &fx, 1.0, None, None);
    }
    {
        let p = dl.begin_layer(ClipRect::new(250.0, 395.0, 380.0, 510.0), 0, 0, false, false, LayerKey::NONE);
        dl.add_rect_filled(v(275.0, 415.0), v(345.0, 470.0), 0xFFF3_9C12, all(12.0), f);
        let fx = EffectParams { kind: EffectKind::Shadow, radius: 8.0, offset_x: 6.0, offset_y: 8.0, color: 0xA000_0000, ..EffectParams::default() };
        dl.end_layer(p, &fx, 1.0, None, None);
    }
    {
        let p = dl.begin_layer(ClipRect::new(400.0, 405.0, 480.0, 485.0), 0, 0, false, false, LayerKey::NONE);
        dl.add_image(t.checker, v(400.0, 405.0), v(480.0, 485.0), u0, u1, white);
        dl.add_circle_filled(v(440.0, 445.0), 20.0, 0xFFFF_FFFF, 0);
        let own = Mat2D::around(v(440.0, 445.0), &Mat2D::rotation(15.0));
        dl.end_layer(p, &EffectParams::default(), 0.9, Some(&own), None);
    }

    // paths: a star by each fill rule, and strokes with each join and cap, one of them
    // translucent over its own corners
    {
        let mut star = Path::default();
        for i in 0..5 {
            let t = 3.141_592_7_f32 * (0.8 * i as f32 - 0.5);
            let q = v(60.0 + t.cos() * 36.0, 330.0 + t.sin() * 36.0);
            if i == 0 {
                star.move_to(q);
            } else {
                star.line_to(q);
            }
        }
        star.close();
        dl.push_transform(&Mat2D::translate(540.0, -290.0));
        fill_path(dl, &star, 0xFF2D_7FF9, FillRule::Winding);
        dl.pop_transform();
        dl.push_transform(&Mat2D::translate(540.0, -205.0));
        fill_path(dl, &star, 0xFF2D_7FF9, FillRule::OddEven);
        dl.pop_transform();

        let mut bend = Path::default();
        bend.move_to(v(548.0, 292.0));
        bend.line_to(v(580.0, 312.0));
        bend.line_to(v(552.0, 330.0));
        bend.quad_to(v(600.0, 380.0), v(626.0, 300.0));
        let mut st = StrokeStyle { width: 7.0, join: Join::Round, cap: Cap::Round, ..StrokeStyle::default() };
        stroke_path(dl, &bend, 0x90C0_392B, &st);
        dl.push_transform(&Mat2D::translate(0.0, 44.0));
        st.join = Join::Miter;
        st.cap = Cap::Square;
        st.width = 3.0;
        stroke_path(dl, &bend, 0xFF1E_8449, &st);
        dl.pop_transform();
    }

    // a recording, replayed twice: once where it was made, once elsewhere
    {
        let mut rec = DrawRecording::default();
        let m = dl.record_begin();
        dl.push_transform(&Mat2D::translate(500.0, 395.0));
        draw_cell(dl, t);
        dl.pop_transform();
        if dl.record_end(&m, v(500.0, 395.0), &mut rec) {
            dl.replay(&rec, v(500.0, 395.0));
            dl.replay(&rec, v(530.0, 450.0));
        } else {
            println!("  the recording was refused");
        }
    }
}

fn render(dl: &DrawList, band: i32) -> Vec<u8> {
    let mut px = vec![0u8; (W * H * 4) as usize];
    let stride = W as usize * 4;
    let band = if band <= 0 { H } else { band };
    soft::frame_begin(dl, W, H);
    let mut y = 0;
    while y < H {
        let rows = band.min(H - y);
        let mut t = soft::Target { pixels: &mut px[y as usize * stride..(y + rows) as usize * stride], width: W, height: rows, stride, format: soft::PixelFormat::Rgba8888, y0: y, x0: 0 };
        soft::clear(&mut t, 0xFFFF_FFFF, None);
        soft::draw_band(dl, &mut t);
        y += rows;
    }
    soft::frame_end();
    px
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".to_string());
    gpu::init();
    let tex = make_textures();
    let mut dl = DrawList::new();
    build(&mut dl, &tex);

    let mut kinds = [0usize; 4];
    for c in dl.commands() {
        kinds[c.kind as usize] += c.elem_count as usize;
    }
    println!("the sheet: {} commands; {} rects, {} quads, {} shapes, {} mesh indices ({} vertices)", dl.commands().len(), kinds[ItemKind::Rects as usize], kinds[ItemKind::Quads as usize], kinds[ItemKind::Shapes as usize], kinds[ItemKind::Mesh as usize], dl.vertices().len());

    let whole = render(&dl, 0);
    let mut failed = 0;
    let mut check = |ok: bool, what: &str| {
        println!("  {}  {}", if ok { "ok  " } else { "FAIL" }, what);
        if !ok {
            failed += 1;
        }
    };
    check(std::fs::write(format!("{out}/sheet.rgba"), &whole).is_ok(), "the sheet, written");
    check(whole == render(&dl, 16), "in bands of 16 rows: the same pixels");
    check(whole == render(&dl, 1), "a row at a time: the same pixels");
    let mut grabbed = Vec::new();
    check(gpu::render_to_rgba(&dl, W, H, &mut grabbed) && grabbed.len() == whole.len(), "render_to_rgba()");
    println!("{}", if failed > 0 { format!("{failed} check(s) failed") } else { "all checks held".to_string() });
    std::process::exit(if failed > 0 { 1 } else { 0 });
}
