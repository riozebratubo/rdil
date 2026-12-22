//! TextArea clip probe (2026-10-09): a short TextArea's scrolled text stays inside its box
//! -- DIL's tests/regress/textarea-clip-1009/textarea_clip_1009_dtest.cpp against
//! screens/textarea-clip-1009.dil. The selection's rectangles stand in for the glyphs (a
//! headless grab draws none), so the suite needs pictures (`--features grab`).

#![cfg_attr(not(feature = "grab"), allow(unused))]

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::textarea_clip_1009::TextAreaClip1009;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::generated::NoUp;

type P = TextAreaClip1009;
type S = Screen<P>;

#[cfg(feature = "grab")]
mod clip {
    use super::*;
    use rdil_test::grab::Bitmap;

    /// How many pixels of a rect are the selection's magenta.
    fn magenta(b: &Bitmap, x0: i32, y0: i32, x1: i32, y1: i32) -> i32 {
        let mut n = 0;
        for y in y0.max(0)..y1.min(b.h) {
            for x in x0.max(0)..x1.min(b.w) {
                let i = ((y * b.w + x) * 4) as usize;
                if b.rgba[i] > 200 && b.rgba[i + 1] < 80 && b.rgba[i + 2] > 200 {
                    n += 1;
                }
            }
        }
        n
    }

    /// How many pixels of a rect differ by 12 or more between two grabs.
    fn rect_changed(a: &Bitmap, b: &Bitmap, x0: i32, y0: i32, x1: i32, y1: i32) -> i32 {
        let mut n = 0;
        for y in y0.max(0)..y1.min(a.h.min(b.h)) {
            for x in x0.max(0)..x1.min(a.w.min(b.w)) {
                let (i, j) = (((y * a.w + x) * 4) as usize, ((y * b.w + x) * 4) as usize);
                if (0..3).any(|k| (i32::from(a.rgba[i + k]) - i32::from(b.rgba[j + k])).abs() >= 12) {
                    n += 1;
                }
            }
        }
        n
    }

    pub fn check_one(id: &str, outer_scroll: bool, dialog: bool, inset: Option<fn(&S) -> f64>) {
        let mut s: S = Screen::with(ScreenOptions { width: 820.0, height: 900.0, scale: 1.0, ..Default::default() });
        expect2!(s.settle(2000), "the screen settles");
        if dialog {
            s.call_with(|k, cx, c| k.fn_open_dialog(cx, c, &mut NoUp));
            s.settle(2000);
        }
        s.call_with(|k, cx, c| k.fn_fill(cx, c, &mut NoUp));
        s.frames(5);
        let sel = format!("#{id}");
        let mut ta = s.rect(&sel);
        // A view filled by an area: the box is topInset below the view's top.
        let inn = inset.map_or(0.0, |f| f(&s) as f32);
        let floats = T::text_field_floating_label(s.cx());
        expect2!(inset.is_none() || inn > 1.0 || !floats, format!("{id}: the area has a top inset ({inn})"));
        ta.y += inn;
        ta.h -= inn;
        // The text stops this far inside the box's top and bottom edges, and so does the bar.
        let gap = T::text_field_padding_y(s.cx()) as i32;
        let before = s.grab();
        expect2!(before.ok(), "the screen grabs");
        let r = |r: rdil_ui::Rect| (r.x as i32, r.y as i32, (r.x + r.w) as i32, (r.y + r.h) as i32);
        let (x0, y0, x1, y1) = r(ta);
        let inside0 = magenta(&before, x0, y0, x1, y1);
        expect2!(inside0 > 100, format!("{id}: the selection shows inside the box ({inside0} px)"));
        let above0 = magenta(&before, x0, y0 - 70, x1, y0 - 1);
        let (cx, cy) = (ta.x + ta.w * 0.5, ta.y + ta.h * 0.5);
        for _ in 0..6 {
            s.wheel(cx, cy, 0.0, -1.0);
        }
        s.frames(10);
        let during = s.grab();
        let mut ta2 = s.rect(&sel);
        ta2.y += inn;
        ta2.h -= inn;
        expect2!(!outer_scroll || ta2.y == ta.y, format!("{id}: the page did not move ({} -> {})", ta.y, ta2.y));
        let (x0, y0, x1, y1) = r(ta2);
        let above = magenta(&during, x0, y0 - 70, x1, y0 - 1);
        let below = magenta(&during, x0, y1 + 1, x1, y1 + 70);
        let gap_top = magenta(&during, x0, y0 + 1, x1, y0 + gap - 1);
        let gap_bot = magenta(&during, x0, y1 - gap + 1, x1, y1 - 1);
        expect2!(gap_top == 0 && gap_bot == 0, format!("{id}: the text is cut {gap} inside the box's edges: {gap_top} px in the top gap, {gap_bot} in the bottom one"));
        // The bar shows while the text moves, and only within that same span.
        let (bx0, bx1) = (x1 - 12, x1 - 1);
        let bar_mid = rect_changed(&before, &during, bx0, y0 + gap + 2, bx1, y1 - gap - 2);
        let bar_top = rect_changed(&before, &during, bx0, (ta2.y - inn) as i32 + 1, bx1, y0 + gap - 2);
        let bar_bot = rect_changed(&before, &during, bx0, y1 - gap + 2, bx1, y1 - 1);
        expect2!(bar_mid >= 10, format!("{id}: the bar shows while the text moves ({bar_mid} px)"));
        expect2!(bar_top == 0 && bar_bot == 0, format!("{id}: the bar stays within the text's span: {bar_top} px above it, {bar_bot} below"));
        expect2!(above == 0 && above0 == 0, format!("{id}: nothing of the text above the box after scrolling: {above} px (before {above0})"));
        expect2!(below == 0, format!("{id}: nothing of the text below the box: {below} px"));
        // A touch drag too, which goes through the Flickable's finger.
        s.swipe_at(cx, cy, 0.0, -60.0, 250);
        s.frames(10);
        let dragged = s.grab();
        let mut ta3 = s.rect(&sel);
        ta3.y += inn;
        let above2 = magenta(&dragged, ta3.x as i32, ta3.y as i32 - 70, (ta3.x + ta3.w) as i32, ta3.y as i32 - 1);
        expect2!(above2 == 0, format!("{id}: nothing above after a drag: {above2} px"));
    }
}

#[cfg(feature = "grab")]
rdil_test!(TextAreaClip, plain, { clip::check_one("tao", false, false, None) });
#[cfg(feature = "grab")]
rdil_test!(TextAreaClip, in_a_column, { clip::check_one("tac", false, false, None) });
#[cfg(feature = "grab")]
rdil_test!(TextAreaClip, in_a_scroll_view_page, { clip::check_one("tas", true, false, None) });
// The view is what scrolls, so the rect checked is the view's.
#[cfg(feature = "grab")]
rdil_test!(TextAreaClip, filling_a_scroll_view, { clip::check_one("svb", false, false, Some(|s| s.tab_inset())) });
#[cfg(feature = "grab")]
rdil_test!(TextAreaClip, filling_a_scroll_view_in_a_dialog, { clip::check_one("svd", false, true, Some(|s| s.tad_inset())) });

rdil_test_main!();
