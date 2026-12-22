//! SVG icons (DIL's tests/controls-core/icon_dtest.cpp), against
//! screens/icon-test.dil and screens/icon-sheet.dil. No window and no GL: what a frame put
//! in the draw list is rasterised here on the CPU, from the triangles and their vertex
//! colours (the anti-aliased fringe is vertex alpha, so this is what the GPU would have made
//! to within rounding), and the test looks at pixels. The sheet of the 35 an app icons is
//! written beside the test program as sheet-dil.ppm, as DIL's is for
//! an app's suite.

use rdil_render::draw::{ClipRect, DrawList, DrawVert};
use rdil_render::draw::Vec2;
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::icon_sheet::IconSheet;
use rdil_test_controls::style::icon_test::IconTest;
use rdil_ui::pictures::ImageStatus;
use rdil_ui::{Component, Cx, ItemId};

fn check(ok: bool, what: &str) {
    expect2!(ok, what);
}

// ---- a rasteriser for the draw list ----

/// Straight (not premultiplied) colour and coverage.
#[derive(Clone, Copy, Default)]
struct Pixel {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

struct Raster {
    w: i32,
    h: i32,
    px: Vec<Pixel>,
}

impl Raster {
    fn new(w: i32, h: i32) -> Raster {
        Raster { w, h, px: vec![Pixel::default(); (w * h) as usize] }
    }

    fn at(&self, x: i32, y: i32) -> Pixel {
        self.px[(y * self.w + x) as usize]
    }

    /// Source-over, as the GPU does it: the source is premultiplied, as a DrawList
    /// vertex's colour is, and the pixel keeps straight colour, which is what the checks
    /// compare.
    fn blend(&mut self, x: i32, y: i32, r: f32, g: f32, b: f32, a: f32) {
        let d = &mut self.px[(y * self.w + x) as usize];
        let oa = a + d.a * (1.0 - a);
        if oa <= 0.0 {
            return;
        }
        d.r = (r + d.r * d.a * (1.0 - a)) / oa;
        d.g = (g + d.g * d.a * (1.0 - a)) / oa;
        d.b = (b + d.b * d.a * (1.0 - a)) / oa;
        d.a = oa;
    }

    fn fill(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.px.fill(Pixel { r, g, b, a });
    }

    fn draw(&mut self, dl: &DrawList) {
        let (v, idx) = (dl.vertices(), dl.indices());
        for c in dl.commands() {
            // No window began this list, so nothing pushed the outermost clip: a run whose
            // clip is all zeros is one with no clip at all.
            let unclipped = c.clip == ClipRect::default();
            if c.pass != 0 || (c.clip.empty() && !unclipped) {
                continue;
            }
            let clip = if unclipped { ClipRect::new(0.0, 0.0, self.w as f32, self.h as f32) } else { c.clip };
            let mut i = 0;
            while i + 2 < c.elem_count {
                let at = |k: u32| v[idx[(c.idx_offset + i + k) as usize] as usize];
                self.tri(at(0), at(1), at(2), clip);
                i += 3;
            }
        }
    }

    /// Whether the edge from `p` to `q` of a triangle of signed area `area` is a top or a
    /// left one: the triangle's own, where a pixel's centre lies exactly on it.
    fn owns(p: Vec2, q: Vec2, area: f32) -> bool {
        let (dx, dy) = if area > 0.0 { (q.x - p.x, q.y - p.y) } else { (p.x - q.x, p.y - q.y) };
        dy < 0.0 || (dy == 0.0 && dx > 0.0)
    }

    /// Pixel centres, barycentric colour: what a GPU does without multisampling.
    fn tri(&mut self, a: DrawVert, b: DrawVert, c: DrawVert, clip: ClipRect) {
        let minx = a.pos.x.min(b.pos.x.min(c.pos.x));
        let maxx = a.pos.x.max(b.pos.x.max(c.pos.x));
        let miny = a.pos.y.min(b.pos.y.min(c.pos.y));
        let maxy = a.pos.y.max(b.pos.y.max(c.pos.y));
        let x0 = 0.max(minx.max(clip.x0).floor() as i32);
        let x1 = (self.w - 1).min(maxx.min(clip.x1).ceil() as i32);
        let y0 = 0.max(miny.max(clip.y0).floor() as i32);
        let y1 = (self.h - 1).min(maxy.min(clip.y1).ceil() as i32);
        let area = (b.pos.x - a.pos.x) * (c.pos.y - a.pos.y) - (c.pos.x - a.pos.x) * (b.pos.y - a.pos.y);
        if area.abs() < 1e-6 {
            return;
        }
        let chan = |col: u32, shift: u32| ((col >> shift) & 255) as f32 / 255.0;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                if px < clip.x0 || px >= clip.x1 || py < clip.y0 || py >= clip.y1 {
                    continue;
                }
                let w0 = ((b.pos.x - px) * (c.pos.y - py) - (c.pos.x - px) * (b.pos.y - py)) / area;
                let w1 = ((c.pos.x - px) * (a.pos.y - py) - (a.pos.x - px) * (c.pos.y - py)) / area;
                let w2 = ((a.pos.x - px) * (b.pos.y - py) - (b.pos.x - px) * (a.pos.y - py)) / area;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                // A centre exactly on an edge is one triangle's, not both its neighbours':
                // the GPU's top-left rule.
                if (w0 == 0.0 && !Self::owns(b.pos, c.pos, area)) || (w1 == 0.0 && !Self::owns(c.pos, a.pos, area)) || (w2 == 0.0 && !Self::owns(a.pos, b.pos, area)) {
                    continue;
                }
                // 0xAABBGGRR
                let col: [f32; 4] = std::array::from_fn(|k| {
                    let sh = k as u32 * 8;
                    w0 * chan(a.col, sh) + w1 * chan(b.col, sh) + w2 * chan(c.col, sh)
                });
                self.blend(x, y, col[0], col[1], col[2], col[3]);
            }
        }
    }

    fn save_ppm(&self, path: &std::path::Path) -> bool {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        for p in &self.px {
            // Over white, which is what a picture on paper looks like.
            let a = p.a;
            for ch in [p.r, p.g, p.b] {
                out.push((255.0 * (ch * a + (1.0 - a))).round() as u8);
            }
        }
        // A file just written can be held a moment by whatever scans it.
        (0..20).any(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            std::fs::write(path, &out).is_ok()
        })
    }
}

/// The last frame, rasterised.
fn capture<T: Component>(s: &Screen<T>, w: i32, h: i32) -> Raster {
    let mut r = Raster::new(w, h);
    r.draw(s.draw_list());
    r
}

fn near_px(p: Pixel, r: f32, g: f32, b: f32, a: f32) -> bool {
    let tol = 0.03;
    if (p.a - a).abs() > tol {
        return false;
    }
    if a < 0.02 {
        return true; // no colour to speak of
    }
    (p.r - r).abs() <= tol && (p.g - g).abs() <= tol && (p.b - b).abs() <= tol
}

fn describe(p: Pixel) -> String {
    format!("rgba({:.2} {:.2} {:.2} {:.2})", p.r, p.g, p.b, p.a)
}

/// A pixel `dx`, `dy` into an item.
fn at(r: &Raster, cx: &Cx, it: ItemId, dx: f32, dy: f32) -> Pixel {
    let f = cx.tree.frame(it);
    r.at((f.x + dx) as i32, (f.y + dy) as i32)
}

#[allow(clippy::too_many_arguments)]
fn expect(r: &Raster, cx: &Cx, it: ItemId, dx: f32, dy: f32, cr: f32, cg: f32, cb: f32, ca: f32, what: &str) {
    let p = at(r, cx, it, dx, dy);
    check(near_px(p, cr, cg, cb, ca), &format!("{what} -- got {}", describe(p)));
}

fn opts(w: f32, h: f32) -> ScreenOptions {
    ScreenOptions { width: w, height: h, scale: 1.0, dt: 0.016, start: 0.0 }
}

rdil_test!(Icon, shapes, {
    let mut s: Screen<IconTest> = Screen::with_setup(opts(400.0, 1000.0), rdil_test_controls::icons::register);
    s.frames(4);
    let r = capture(&s, 400, 1000);
    let id = |s: &mut Screen<IconTest>, name: &str| s.find(&format!("#{name}")).item().expect(name);
    let [square, ring, moved, bar, faded, star, overlap, tinted, named, natural, lab] = ["square", "ring", "moved", "bar", "faded", "star", "overlap", "tinted", "named", "natural", "lab"].map(|n| id(&mut s, n));
    let cx = s.cx();
    // Each of these is a 10-unit viewBox in a 100 px box: 10 px a unit.
    expect(&r, cx, square, 50.0, 50.0, 1.0, 0.0, 0.0, 1.0, "a rect fills its middle");
    expect(&r, cx, square, 10.0, 10.0, 0.0, 0.0, 0.0, 0.0, "and leaves the corner alone");
    expect(&r, cx, square, 17.0, 50.0, 0.0, 0.0, 0.0, 0.0, "outside its left edge (x = 20)");
    expect(&r, cx, square, 23.0, 50.0, 1.0, 0.0, 0.0, 1.0, "inside its left edge");
    expect(&r, cx, square, 77.0, 77.0, 1.0, 0.0, 0.0, 1.0, "inside its far corner");
    expect(&r, cx, square, 83.0, 50.0, 0.0, 0.0, 0.0, 0.0, "outside its right edge (x = 80)");
    // Two circles in one path, evenodd: a ring, radii 20 and 40 px.
    expect(&r, cx, ring, 50.0, 50.0, 0.0, 0.0, 0.0, 0.0, "a ring is empty in the middle (evenodd)");
    expect(&r, cx, ring, 50.0, 80.0, 0.0, 0.0, 1.0, 1.0, "and blue between the radii");
    expect(&r, cx, ring, 50.0, 95.0, 0.0, 0.0, 0.0, 0.0, "and empty outside");
    expect(&r, cx, ring, 78.0, 50.0, 0.0, 0.0, 1.0, 1.0, "on the right of it too");
    // translate(5 0) scale(0.5) on a 10x10 rect: x 5..10, y 0..5.
    expect(&r, cx, moved, 75.0, 25.0, 0.0, 1.0, 0.0, 1.0, "a transform moves and shrinks the rect");
    expect(&r, cx, moved, 25.0, 75.0, 0.0, 0.0, 0.0, 0.0, "nothing where it was");
    expect(&r, cx, moved, 25.0, 25.0, 0.0, 0.0, 0.0, 0.0, "nor to the left of it");
    // stroke: style wins over the attribute, butt caps, 2 units wide.
    expect(&r, cx, bar, 50.0, 50.0, 1.0, 0.502, 0.0, 1.0, "a stroke takes `style` over the attribute");
    expect(&r, cx, bar, 50.0, 35.0, 0.0, 0.0, 0.0, 0.0, "and is as wide as it says: above");
    expect(&r, cx, bar, 50.0, 65.0, 0.0, 0.0, 0.0, 0.0, "and below");
    expect(&r, cx, bar, 5.0, 50.0, 0.0, 0.0, 0.0, 0.0, "and butt caps stop at the end (x = 10)");
    expect(&r, cx, bar, 15.0, 50.0, 1.0, 0.502, 0.0, 1.0, "having begun there");
    // opacity multiplies into the alpha of everything under it.
    expect(&r, cx, faded, 50.0, 50.0, 0.0, 0.0, 0.0, 0.5, "opacity is alpha");
    // Contours that cross are filled by the rule, as a Shape fills them.
    expect(&r, cx, star, 50.0, 50.0, 1.0, 1.0, 0.0, 1.0, "a self-crossing star is filled in the middle (nonzero)");
    expect(&r, cx, star, 50.0, 15.0, 1.0, 1.0, 0.0, 1.0, "and in its points");
    expect(&r, cx, star, 50.0, 75.0, 0.0, 0.0, 0.0, 0.0, "and empty in the notch between two points");
    expect(&r, cx, star, 25.0, 70.0, 0.0, 0.0, 0.0, 0.0, "and beside its lower left point");
    expect(&r, cx, overlap, 50.0, 50.0, 0.0, 0.0, 0.0, 0.0, "two squares overlapping under evenodd leave a hole");
    expect(&r, cx, overlap, 25.0, 25.0, 0.0, 1.0, 1.0, 1.0, "and fill the first");
    expect(&r, cx, overlap, 75.0, 75.0, 0.0, 1.0, 1.0, 1.0, "and the second");
    // tint replaces the colour and keeps the shape.
    expect(&r, cx, tinted, 50.0, 50.0, 0.0, 0.0, 1.0, 1.0, "a tint replaces the colour");
    expect(&r, cx, tinted, 10.0, 10.0, 0.0, 0.0, 0.0, 0.0, "and leaves the shape as it was");
    // natural size: the file's, in dp.
    let nf = cx.tree.frame(natural);
    check((nf.w - 10.0).abs() < 0.01 && (nf.h - 10.0).abs() < 0.01, &format!("an Image with no size is as large as the SVG says: {}x{}", nf.w, nf.h));
    // A name worked out while running finds the icon compiled from the manifest.
    check(cx.tree.image_status(named) == ImageStatus::Ready, "a name finds its icon");
    check(cx.tree.image_natural_size(named).w == 24.0, "and its size");
    let mut inked = 0;
    for y in 0..48 {
        for x in 0..48 {
            inked += i32::from(at(&r, cx, named, x as f32, y as f32).a > 0.5);
        }
    }
    check(inked > 60, &format!("and draws it ({inked} opaque pixels)"));
    // The + of add.svg: the middle of a 48 px box is on both bars.
    expect(&r, cx, named, 24.0, 24.0, 0.0, 0.0, 0.0, 1.0, "the middle of the plus is inked");
    expect(&r, cx, named, 6.0, 6.0, 0.0, 0.0, 0.0, 0.0, "and its corner is not");
    // An IconLabel, which is what every button-like control shows: its picture is drawn,
    // tinted with iconColor.
    let lf = cx.tree.frame(lab);
    let mut red = 0;
    for y in 0..lf.h as i32 {
        for x in 0..lf.w as i32 {
            let p = at(&r, cx, lab, x as f32, y as f32);
            // The bars of add.svg are 1.5 px wide at 18 px: mostly fringe.
            red += i32::from(p.a > 0.3 && p.r > 0.9 && p.g < 0.1 && p.b < 0.1);
        }
    }
    check(red > 20, &format!("an IconLabel shows its icon in its iconColor ({red} red pixels in {}x{})", lf.w, lf.h));
    // The same name, changed: another icon, and nothing when there is none.
    s.between(|k, cx, c| k.set_name(cx, c, "icons/close.svg".into()));
    s.frames(2);
    let r2 = capture(&s, 400, 1000);
    let cx = s.cx();
    expect(&r2, cx, named, 24.0, 24.0, 0.0, 0.0, 0.0, 1.0, "close.svg's cross crosses in the middle");
    expect(&r2, cx, named, 24.0, 6.0, 0.0, 0.0, 0.0, 0.0, "and add.svg's top bar is gone");
});

rdil_test!(Icon, sheet, {
    let mut s: Screen<IconSheet> = Screen::with_setup(opts(672.0, 480.0), rdil_test_controls::icons::register);
    s.frames(4);
    let mut r = Raster::new(672, 480);
    r.fill(1.0, 1.0, 1.0, 1.0);
    r.draw(s.draw_list());
    // Beside the test program, whatever directory it was started from.
    let sheet = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("sheet-dil.ppm"))).unwrap_or_else(|| "sheet-dil.ppm".into());
    check(r.save_ppm(&sheet), &format!("the sheet is written to {}", sheet.display()));
    let ink = r.px.iter().filter(|p| p.r < 0.5).count();
    check(ink > 5000, &format!("the sheet has ink on it ({ink} dark pixels)"));
});

rdil_test_main!();
