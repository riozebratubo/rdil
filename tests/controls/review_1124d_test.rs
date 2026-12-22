//! Controls review 2026-11-24d, pass 42 (DIL's tests/controls-core/review_1124d_probe_dtest.cpp),
//! against screens/review-1124d-probe.dil, with a real face so text draws ink: press and
//! hover looks, one line of text on the same rows, the keyboard's focus, a flat press in
//! dark, an empty Button's height, the touch handles' and bar's colours, and checked
//! disabled / highlighted toggles. All but the height need `--features grab`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::review_1124d_probe::Review1124d;

type S = Screen<Review1124d>;

fn screen_at(scale: f32, dark: bool) -> S {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if face.is_some() {
        rdil_render::font::set_default(face, 16.0 * scale);
    }
    let o = ScreenOptions { width: 600.0, height: 520.0, scale, dt: 1.0 / 60.0, start: 0.0 };
    Screen::with_setup(o, |cx| rdil_test_controls::style::theme::Theme::set_dark(cx, dark))
}

fn settle(s: &mut S) {
    s.frames(10);
    s.idle(2000);
    s.frames(10);
}

rdil_test!(Ctl1124dHeight, empty_button_as_tall, {
    let mut s = screen_at(1.0, false);
    settle(&mut s);
    let (a, b) = (s.rect("#bEmpty").h, s.rect("#bText").h);
    verify2!(a == b, format!("a Button with no text is {a} px, one with text {b}"));
});

#[cfg(feature = "grab")]
mod pictures {
    use super::*;
    use rdil_test::grab::Bitmap;
    use rdil_ui::Rect;
    use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
    use rdil_ui::textinput::MenuAction;

    /// How many pixels of `r` (px) differ by more than 1 between `a` and `b`, and the
    /// largest channel difference.
    #[derive(Default)]
    pub struct Diff {
        pub n: i32,
        pub worst: i32,
    }

    fn px(b: &Bitmap, x: i32, y: i32) -> &[u8] {
        let i = ((y * b.w + x) * 4) as usize;
        &b.rgba[i..i + 4]
    }

    fn most(p: &[u8], q: &[u8]) -> i32 {
        (0..3).map(|k| (i32::from(p[k]) - i32::from(q[k])).abs()).max().unwrap_or(0)
    }

    pub fn diff(a: &Bitmap, b: &Bitmap, r: Rect) -> Diff {
        let mut d = Diff::default();
        let (x0, y0, x1, y1) = (r.x as i32, r.y as i32, (r.x + r.w) as i32, (r.y + r.h) as i32);
        for y in y0.max(0)..y1.min(a.h) {
            for x in x0.max(0)..x1.min(a.w) {
                let m = most(px(a, x, y), px(b, x, y));
                if m > 1 {
                    d.n += 1;
                }
                d.worst = d.worst.max(m);
            }
        }
        d
    }

    fn grow(r: Rect, by: f32) -> Rect {
        Rect { x: r.x - by, y: r.y - by, w: r.w + by * 2.0, h: r.h + by * 2.0 }
    }

    fn said(what: &str, d: &Diff) -> String {
        format!("{what}: {} px, worst {}", d.n, d.worst)
    }

    fn mouse(s: &mut S, kind: InputKind, x: f32, y: f32) {
        s.input(kind, 0, x, y, PointerDevice::Mouse, LEFT_BUTTON);
        s.frame();
    }

    rdil_test!(Ctl1124dStates, press_and_hover_show, {
        {
            // ComboBox: held by a finger (no hover), against at rest; released off it, as a
            // release on it opens the list.
            let mut s = screen_at(1.0, false);
            settle(&mut s);
            let r = s.rect("#cb");
            let (x, y) = (r.x + r.w * 0.3, r.y + r.h * 0.5);
            let rest = s.grab();
            s.press(1, x, y);
            s.advance(300);
            let d = diff(&s.grab(), &rest, r);
            verify2!(d.n > 30 && d.worst >= 5, said("a held ComboBox looks as one at rest", &d));
            s.release(1, x + 400.0, y);
        }
        {
            // Dial: under the pointer, then held, against at rest.
            let mut s = screen_at(1.0, false);
            settle(&mut s);
            let r = s.rect("#dial");
            let rest = s.grab();
            s.hover(r.x + r.w * 0.5, r.y + r.h * 0.5);
            s.advance(500);
            let h = diff(&s.grab(), &rest, grow(r, 4.0));
            verify2!(h.n > 20 && h.worst >= 5, said("a hovered Dial looks as one at rest", &h));
            mouse(&mut s, InputKind::Press, r.x + r.w * 0.5, r.y + r.h * 0.5);
            s.advance(300);
            let p = diff(&s.grab(), &rest, grow(r, 4.0));
            verify2!(p.n > 20 && p.worst >= 5, said("a held Dial looks as one at rest", &p));
            mouse(&mut s, InputKind::Release, r.x + r.w * 0.5, r.y + r.h * 0.5);
        }
        {
            // SwipeDelegate: under the pointer, against at rest.
            let mut s = screen_at(1.0, false);
            settle(&mut s);
            let r = s.rect("#sw");
            let rest = s.grab();
            s.hover(r.x + r.w * 0.5, r.y + r.h * 0.5);
            s.advance(500);
            let h = diff(&s.grab(), &rest, r);
            verify2!(h.n > 100, said("a hovered SwipeDelegate looks as one at rest", &h));
        }
    });

    /// The rows (px, from the box's top) on which `with` and `none` differ inside `r`.
    fn ink_rows(with: &Bitmap, none: &Bitmap, r: Rect) -> Option<(i32, i32)> {
        let mut rows = None;
        for y in r.y as i32..(r.y + r.h) as i32 {
            if diff(with, none, Rect { x: r.x, y: y as f32, w: r.w, h: 1.0 }).n > 0 {
                let at = y - r.y as i32;
                rows = Some(rows.map_or((at, at), |(t, _)| (t, at)));
            }
        }
        rows
    }

    rdil_test!(Ctl1124dBaseline, one_line_same_rows, {
        for sc in [1.0f32, 1.5, 2.625] {
            let mut s = screen_at(sc, false);
            settle(&mut s);
            let with = s.grab();
            s.between(|k, cx, c| k.set_t(cx, c, "".into()));
            settle(&mut s);
            let none = s.grab();
            let ids = ["#tf", "#tcb", "#ta"];
            let mut rows = [(0, 0); 3];
            for i in 0..3 {
                let r = s.rect(ids[i]);
                match ink_rows(&with, &none, r) {
                    Some(tb) => rows[i] = tb,
                    None => verify2!(false, format!("no ink in {}", ids[i])),
                }
            }
            let at = format!(" at {}/1000: TextField {}..{}, ComboBox {}..{}, TextArea {}..{}", (sc * 1000.0) as i32, rows[0].0, rows[0].1, rows[1].0, rows[1].1, rows[2].0, rows[2].1);
            verify2!(rows[0] == rows[1] && rows[1] == rows[2], format!("one line of text on different rows{at}"));
        }
    });

    rdil_test!(Ctl1124dFocus, keyboard_focus_shows, {
        let ids = ["#chk", "#sl", "#del"];
        for dark in [false, true] {
            for i in 0..3 {
                let mut s = screen_at(1.0, dark);
                settle(&mut s);
                let r = s.rect(ids[i]);
                let rest = s.grab();
                s.between(|k, cx, c| k.set_cmd(cx, c, i as i32 + 1));
                settle(&mut s);
                let focused = s.grab();
                let d = diff(&focused, &rest, grow(r, 6.0));
                let what = format!("{}{}", ids[i], if dark { " (dark)" } else { " (light)" });
                if i == 2 {
                    verify2!(d.n > 100, said(&format!("{what} shows no keyboard focus"), &d));
                } else {
                    verify2!(d.worst >= 12, said(&format!("{what} shows the keyboard's focus faintly"), &d));
                }
                if i == 0 {
                    // The label's ink box, from taking its text away, and what the focus
                    // changed in it.
                    s.between(|k, cx, c| k.set_t2(cx, c, "".into()));
                    settle(&mut s);
                    let bare = s.grab();
                    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, -1, -1);
                    for y in r.y as i32..(r.y + r.h) as i32 {
                        for x in r.x as i32..(r.x + r.w) as i32 {
                            if most(px(&focused, x, y), px(&bare, x, y)) > 1 {
                                x0 = x0.min(x);
                                y0 = y0.min(y);
                                x1 = x1.max(x);
                                y1 = y1.max(y);
                            }
                        }
                    }
                    verify2!(x1 >= x0, "no label ink");
                    let label = Rect { x: x0 as f32, y: y0 as f32, w: (x1 - x0 + 1) as f32, h: (y1 - y0 + 1) as f32 };
                    // At rest with the label against focused with it, over the label's
                    // box: no ring there (a veil may reach the first letter; a ring's rim
                    // is solid).
                    let over = diff(&focused, &rest, label);
                    verify2!(over.worst < 80, said("the CheckBox's focus ring crosses its label", &over));
                }
            }
        }
    });

    rdil_test!(Ctl1124dPress, flat_press_shows_in_dark, {
        let mut s = screen_at(1.0, true);
        settle(&mut s);
        let r = s.rect("#flat");
        let rest = s.grab();
        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        s.press(1, x, y); // a finger: no hover in between
        s.advance(300);
        let d = diff(&s.grab(), &rest, r);
        verify2!(d.worst >= 8, said("a press on a flat Button hardly shows in dark", &d));
        s.release(1, x + 400.0, y);
    });

    fn near(p: &[u8], rgb: u32, tol: i32) -> bool {
        (0..3).all(|k| (i32::from(p[k]) - ((rgb >> (16 - 8 * k)) & 0xff) as i32).abs() <= tol)
    }

    rdil_test!(Ctl1124dHandles, themed_handles_and_bar, {
        let mut s = screen_at(1.0, false);
        settle(&mut s);
        let ti = s.find("#ti").item();
        let ok = ti.is_some_and(|t| s.cx().tree.text_input(t).is_some());
        verify2!(ok, "#ti is no TextInput");
        let Some(ti) = ti else { return };
        let f = { let t = &s.cx().tree; t.drawn(ti, t.frame(ti)) };
        s.press(1, f.x + 8.0, f.y + f.h * 0.5);
        s.frames(70);
        s.release(1, f.x + 8.0, f.y + f.h * 0.5);
        s.frames(3);
        let shown = s.cx().tree.text_input(ti).is_some_and(|e| e.handles_shown());
        verify2!(shown, "a long press shows no handles");
        let g = s.grab();
        let h = { let t = &s.cx().tree; t.drawn(ti, t.text_handle_rect(ti, 1)) };
        let (mut green, mut purple) = (0, 0);
        for y in h.y as i32..((h.y + h.h) as i32).min(g.h) {
            for x in h.x as i32..((h.x + h.w) as i32).min(g.w) {
                let p = px(&g, x, y);
                green += i32::from(near(p, 0x20c040, 6));
                purple += i32::from(near(p, 0x7a5af0, 6));
            }
        }
        verify2!(green > 20 && purple == 0, format!("the handle is not drawn in selectionColor: {green} px of it, {purple} of the old purple"));
        let menu = s.cx().tree.text_input(ti).is_some_and(|e| e.menu_shown());
        verify2!(menu, "a long press shows no bar");
        let b = { let t = &s.cx().tree; t.drawn(ti, t.text_menu_rect(ti, MenuAction::Copy)) };
        verify2!(b.w > 4.0 && b.h > 4.0, format!("the bar's Copy is {}x{}", b.w, b.h));
        // Just inside its top edge, clear of the words and the rounded ends.
        let p = px(&g, (b.x + b.w * 0.5) as i32, (b.y + 2.0) as i32);
        verify2!(near(p, 0x202020, 4), format!("the bar is not the field's ink: {},{},{}", p[0], p[1], p[2]));
    });

    /// Two same-sized controls compared pixel by pixel, each over its own rect.
    fn pair(g: &Bitmap, a: Rect, b: Rect) -> Diff {
        let mut d = Diff::default();
        let (w, h) = (a.w.min(b.w) as i32, a.h.min(b.h) as i32);
        for y in 0..h {
            for x in 0..w {
                let m = most(px(g, a.x as i32 + x, a.y as i32 + y), px(g, b.x as i32 + x, b.y as i32 + y));
                if m > 1 {
                    d.n += 1;
                }
                d.worst = d.worst.max(m);
            }
        }
        d
    }

    rdil_test!(Ctl1124dToggle, checked_states_read, {
        for dark in [false, true] {
            let mut s = screen_at(1.0, dark);
            settle(&mut s);
            let g = s.grab();
            let th = if dark { " (dark)" } else { " (light)" };
            let a = pair(&g, s.rect("#tgOnDis"), s.rect("#tgOffDis"));
            verify2!(a.n > 30 && a.worst >= 10, said(&format!("a checked disabled Button looks unchecked{th}"), &a));
            let b = pair(&g, s.rect("#dlOnDis"), s.rect("#dlOffDis"));
            verify2!(b.n > 30 && b.worst >= 10, said(&format!("a checked disabled DelayButton looks unchecked{th}"), &b));
            let c = pair(&g, s.rect("#hiOn"), s.rect("#hiOff"));
            verify2!(c.n > 30 && c.worst >= 20, said(&format!("a highlighted Button looks the same checked{th}"), &c));
        }
    });
}

rdil_test_main!();
