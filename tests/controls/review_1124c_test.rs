//! Controls review 2026-11-24c, pass 41 (DIL's tests/controls-core/review_1124c_probe_dtest.cpp),
//! against screens/review-1124c-probe.dil, with a real face so the Tumbler's rows draw ink:
//! a StackView page written earlier slides over the top one; a spinning Tumbler keeps the
//! row it leaves; a finger press is not hover; a Popup fades in and out; a small rounded box
//! draws the same at any sub-pixel place. All but the hover case read pictures: they need
//! `--features grab`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{rdil_test, rdil_test_main, verify, verify2};
use rdil_test_controls::style::review_1124c_probe::Review1124c;

type S = Screen<Review1124c>;

fn screen(scale: f32) -> S {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if face.is_some() {
        rdil_render::font::set_default(face, 16.0 * scale);
    }
    Screen::with(ScreenOptions { width: 600.0, height: 400.0, scale, dt: 1.0 / 60.0, start: 0.0 })
}

fn settle(s: &mut S) {
    s.frames(60);
}

/// DIL's `s->set_cmd(n)` between frames.
fn cmd(s: &mut S, n: i32) {
    s.between(|k, cx, c| k.set_cmd(cx, c, n));
}

#[cfg(feature = "grab")]
mod pics {
    pub use rdil_test::grab::Bitmap;

    /// Pixels in `b` for which `pick` says yes.
    pub fn count(b: &Bitmap, pick: impl Fn(i32, i32, i32) -> bool) -> usize {
        b.rgba.chunks_exact(4).filter(|p| pick(i32::from(p[0]), i32::from(p[1]), i32::from(p[2]))).count()
    }
    pub fn green(r: i32, g: i32, b: i32) -> bool {
        g > 200 && r < 60 && b < 60
    }
    pub fn blue(r: i32, g: i32, b: i32) -> bool {
        b > 200 && r < 60 && g < 60
    }

    /// The ink of a box (anything unlike the corner, the window's colour), cropped to its
    /// own bounds.
    pub fn ink_of(b: &Bitmap) -> Option<Bitmap> {
        if !b.ok() {
            return None;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (b.w, b.h, -1, -1);
        for y in 0..b.h {
            for x in 0..b.w {
                let i = ((y * b.w + x) * 4) as usize;
                let p = &b.rgba[i..i + 3];
                if (i32::from(p[0]) - i32::from(b.rgba[0])).abs() > 4 || (i32::from(p[1]) - i32::from(b.rgba[1])).abs() > 4 || (i32::from(p[2]) - i32::from(b.rgba[2])).abs() > 4 {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
            }
        }
        if x1 < x0 {
            return None;
        }
        Some(b.crop(x0 as f32, y0 as f32, (x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32))
    }
}

#[cfg(feature = "grab")]
rdil_test!(Ctl1124cStack, earlier_written_page_slides, {
    use pics::*;
    let mut s = screen(1.0);
    settle(&mut s);
    cmd(&mut s, 1); // push(c)
    s.frame();
    settle(&mut s);
    verify!(count(&s.grab_of("#stack"), blue) > 1000);
    cmd(&mut s, 2); // push(b), written before c
    s.frames(3);
    let n = count(&s.grab_of("#stack"), green);
    verify2!(n > 0, "b does not show while it is pushed over c");
    settle(&mut s);
    verify!(count(&s.grab_of("#stack"), green) > 1000);
    cmd(&mut s, 3); // pop(): b slides out over c
    s.frames(3);
    let mid = s.grab_of("#stack");
    verify2!(count(&mid, green) > 0, "b is gone at once when popped");
    verify!(count(&mid, blue) > 0);
    settle(&mut s);
    verify!(count(&s.grab_of("#stack"), green) == 0);
});

#[cfg(feature = "grab")]
rdil_test!(Ctl1124cTumbler, leaving_row_stays_drawn, {
    use pics::*;
    let mut s = screen(1.0);
    settle(&mut s);
    let r = s.rect("#tu");
    // The middle fifth (the current row's text), and how much of it differs from its own
    // corner (the style's background).
    let ink = |s: &S| {
        let b = s.grab().crop(r.x, r.y + r.h * 0.4, r.w, r.h * 0.2);
        let (r0, g0, b0) = (i32::from(b.rgba[0]), i32::from(b.rgba[1]), i32::from(b.rgba[2]));
        count(&b, |rr, gg, bb| (rr - r0).abs() > 60 || (gg - g0).abs() > 60 || (bb - b0).abs() > 60)
    };
    let resting = ink(&s);
    verify!(resting > 10);
    cmd(&mut s, 4); // currentIndex 0 -> 3
    s.frames(2);
    verify2!(ink(&s) > resting / 4, "the middle of the Tumbler is empty on the second frame of a spin");
});

rdil_test!(Ctl1124cHover, finger_press_is_not_hover, {
    use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
    let mut s = screen(1.0);
    settle(&mut s);
    let r = s.rect("#bt");
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5); // scale 1: px are dp
    s.press(1, x, y);
    verify!(s.bt_pressed());
    verify2!(!s.bt_hovered(), "a finger press reads as hovered");
    s.release(1, x, y);
    verify!(!s.bt_hovered());
    settle(&mut s);
    let m = PointerDevice::Mouse;
    s.hover(x, y);
    verify!(s.bt_hovered());
    s.input(InputKind::Press, 0, x, y, m, LEFT_BUTTON);
    s.frame();
    verify!(s.bt_pressed());
    verify2!(s.bt_hovered(), "a mouse press lost hover");
    s.input(InputKind::Release, 0, x, y, m, LEFT_BUTTON);
    s.frame();
    verify!(s.bt_hovered());
});

#[cfg(feature = "grab")]
rdil_test!(Ctl1124cPopup, fades_in_and_out, {
    use pics::*;
    let mut s = screen(1.0);
    if s.enter_ms() <= 0.0 || s.exit_ms() <= 0.0 {
        return; // this style's popups come and go at once (simple)
    }
    settle(&mut s);
    // Inside the popup (x 350, y 200, 200 x 120 dp; scale 1), clear of its corners and
    // its label.
    let (ix, iy, iw, ih) = (400.0, 260.0, 140.0, 50.0);
    let magenta = |r: i32, g: i32, b: i32| r > 230 && b > 230 && g < 20;
    // Magenta part faded into the window: red and blue alike, green well under.
    let tinted = |r: i32, g: i32, b: i32| r > 190 && b > 190 && (r - b).abs() < 16 && g >= 20 && g < r - 30;
    let before = s.grab().crop(ix, iy, iw, ih);
    cmd(&mut s, 5);
    s.frames(2);
    let opening = s.grab().crop(ix, iy, iw, ih);
    verify!(s.pop_opened());
    let n = count(&opening, tinted);
    verify2!(n > 100, format!("no partly faded popup while it opens ({n})"));
    settle(&mut s);
    verify!(count(&s.grab().crop(ix, iy, iw, ih), magenta) == (iw * ih) as usize);
    cmd(&mut s, 6);
    s.frames(2);
    verify2!(!s.pop_opened(), "`opened` waits for the exit");
    let n = count(&s.grab().crop(ix, iy, iw, ih), tinted);
    verify2!(n > 100, format!("no partly faded popup while it closes ({n})"));
    settle(&mut s);
    verify2!(s.grab().crop(ix, iy, iw, ih).rgba == before.rgba, "the popup is still drawn after its exit");
});

#[cfg(feature = "grab")]
rdil_test!(Ctl1124cSnap, small_rounded_box_same_everywhere, {
    use pics::*;
    let mut s = screen(1.25);
    settle(&mut s);
    let all = s.grab();
    let around = |s: &mut S, sel: &str| {
        let r = s.rect(sel);
        ink_of(&all.crop(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0))
    };
    let (a, b) = (around(&mut s, "#boxA"), around(&mut s, "#boxB"));
    verify!(a.is_some() && b.is_some());
    let (Some(a), Some(b)) = (a, b) else { return };
    verify!(a.w == b.w && a.h == b.h);
    verify2!(a.rgba == b.rgba, "the same box draws differently at another sub-pixel place");
});

rdil_test_main!();
