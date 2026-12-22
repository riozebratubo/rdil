//! Controls review 2026-11-24, pass 39 (DIL's tests/controls-core/review_1124_probe_dtest.cpp),
//! against screens/review-1124-probe.dil: path independence, with a real face so text
//! draws and measures.
//!
//! - Ctl1124Theme (`--features grab`): built dark == built light then turned dark, and the
//!   round trips, with a ComboBox, Menu or Dialog up through the flip; an accent and
//!   primary set live == built with them; touched controls then flipped; a Dialog's scrim
//!   follows scrimOpacity and dim while it is up.
//! - Ctl1124Resize: a window resized (or turned), popups up or not, lays out (and, with
//!   `grab`, draws) as one built at that size.
//! - Ctl1124Edge: a ComboBox list, a Menu at a point, a Popup and a ToolTip at 36 places
//!   across the screen stay on it and by what opened them.
//!
//! Left out: Ctl1124Window and Ctl1124Monitor (9 cases) -- popups in windows of their own
//! (DIL's PopupHost): the hosts have them (R10-R13), but rdil_test's Screen has no PopupHost
//! stand-in with monitors to place them on yet (TEST_PARITY.md, owed).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::review_1124_probe::*;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::generated::NoUp;
use rdil_ui::popup::top_frame;
use rdil_ui::{Component, Ctx, Cx, ItemId, Rect};

fn use_face() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if face.is_some() {
        rdil_render::font::set_default(face, 16.0);
    }
}

/// DIL's `s.call(&P::fn_x)`.
fn call<C: Component>(s: &mut Screen<C>, f: fn(&mut C, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

// ---- Ctl1124Theme ----

#[cfg(feature = "grab")]
mod theme {
    use super::*;
    use rdil_test::grab::Bitmap;
    use rdil_test::{compare_gt, verify2};
    use rdil_ui::Color;

    pub type P = Review1124Theme;
    pub type S = Screen<P>;

    pub const IDS: [&str; 44] = ["bt", "btd", "bth", "btf", "btc", "cb", "cbt", "cbd", "rb", "rbd", "sw", "swo", "swd", "tbn", "rbn", "dbn", "sl", "sld", "rs", "pb", "dl", "sp", "spd", "tf", "tfp", "tfd", "ta", "co", "coe", "tb", "gb", "fr", "pn", "tlb", "idl", "cdl", "swd2", "pi", "tu", "lb", "mb", "sc", "pbi", "bi"];

    pub fn screen(setup: impl FnOnce(&mut Cx)) -> S {
        use_face();
        Screen::with_setup(ScreenOptions { width: 1200.0, height: 1000.0, scale: 1.0, ..Default::default() }, setup)
    }

    pub struct Shot {
        pub all: Bitmap,
        pub rects: Vec<Rect>,
        pub popup: Rect,
    }

    #[derive(Clone, Copy, PartialEq)]
    pub enum Pop {
        None,
        Combo,
        MenuP,
        Dlg,
    }

    pub fn settle(s: &mut S) {
        s.settle(2000);
        s.idle(1000);
        s.settle(2000);
    }

    pub fn open_pop(s: &mut S, p: Pop) {
        match p {
            Pop::Combo => call(s, |k, cx, c, up| k.fn_open_combo(cx, c, up)),
            Pop::MenuP => call(s, |k, cx, c, up| k.fn_open_menu(cx, c, up)),
            Pop::Dlg => call(s, |k, cx, c, up| k.fn_open_dialog(cx, c, up)),
            Pop::None => {}
        }
        settle(s);
    }

    pub fn take(s: &mut S, pop: Pop) -> Shot {
        s.frame();
        let all = s.grab();
        let rects = IDS.iter().map(|id| s.rect(&format!("#{id}"))).collect();
        let popup = if pop == Pop::None { Rect::default() } else { top_frame(s.cx()) };
        Shot { all, rects, popup }
    }

    /// start: the theme the screen is built in; flips: dark values set after.
    pub fn shoot(start_dark: bool, flips: &[bool], pop: Pop, pop_first: bool) -> Shot {
        let mut s = screen(|cx| T::set_dark(cx, start_dark));
        s.settle(2000);
        if pop_first {
            open_pop(&mut s, pop);
        }
        for &d in flips {
            T::set_dark(s.cx(), d);
            s.frame();
            settle(&mut s);
        }
        if !pop_first {
            open_pop(&mut s, pop);
        }
        take(&mut s, pop)
    }

    /// The first pixel of `r` where `a` and `b` differ by more than 3, and how many do.
    pub fn diff_in(a: &Bitmap, b: &Bitmap, r: Rect) -> (i32, i32, i32, u32, u32) {
        let (mut n, mut fx, mut fy, mut ca, mut cb) = (0, 0, 0, 0, 0);
        let (x0, y0) = ((r.x as i32).max(0), (r.y as i32).max(0));
        let (x1, y1) = (((r.x + r.w) as i32).min(a.w), ((r.y + r.h) as i32).min(a.h));
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * a.w + x) * 4) as usize;
                let (p, q) = (&a.rgba[i..i + 4], &b.rgba[i..i + 4]);
                if (0..4).any(|c| (i32::from(p[c]) - i32::from(q[c])).abs() > 3) {
                    if n == 0 {
                        (fx, fy) = (x, y);
                        ca = u32::from_be_bytes([p[0], p[1], p[2], p[3]]);
                        cb = u32::from_be_bytes([q[0], q[1], q[2], q[3]]);
                    }
                    n += 1;
                }
            }
        }
        (n, fx, fy, ca, cb)
    }

    pub fn compare_shots(want: &Shot, got: &Shot, what: &str) -> i32 {
        if !want.all.ok() || !got.all.ok() {
            println!("{what}: no grab");
            return 1;
        }
        let mut bad = 0;
        for (i, r) in want.rects.iter().enumerate() {
            let (n, fx, fy, ca, cb) = diff_in(&want.all, &got.all, *r);
            if n > 0 {
                println!("  {what}: #{} differs in {n} px, first at {fx},{fy} want {ca:08x} got {cb:08x}", IDS[i]);
                bad += 1;
            }
        }
        if want.popup.w > 0.0 {
            let (n, fx, fy, ca, cb) = diff_in(&want.all, &got.all, want.popup);
            if n > 0 {
                println!("  {what}: popup differs in {n} px, first at {fx},{fy} want {ca:08x} got {cb:08x}");
                bad += 1;
            }
        }
        let whole = Rect { x: 0.0, y: 0.0, w: want.all.w as f32, h: want.all.h as f32 };
        let (n, fx, fy, ca, cb) = diff_in(&want.all, &got.all, whole);
        if n > 0 {
            println!("  {what}: whole screen differs in {n} px, first at {fx},{fy} want {ca:08x} got {cb:08x}");
        }
        bad + i32::from(n > 0)
    }

    pub fn px(b: &Bitmap, x: i32, y: i32) -> u32 {
        let i = ((y * b.w + x) * 4) as usize;
        u32::from_be_bytes([b.rgba[i], b.rgba[i + 1], b.rgba[i + 2], b.rgba[i + 3]])
    }

    pub fn accent_on(cx: &mut Cx) {
        T::set_accent_color(cx, Color::rgba(0x00, 0x80, 0x70, 255));
        T::set_custom_accent(cx, true);
        T::set_primary_color(cx, Color::rgba(0xd0, 0x60, 0x10, 255));
        T::set_custom_primary(cx, true);
    }

    /// Built with `before`, `act` done to it, `pop` opened, then `live` written.
    pub fn shoot2(before: fn(&mut Cx), act: Option<fn(&mut S)>, live: Option<fn(&mut Cx)>, pop: Pop) -> Shot {
        let mut s = screen(before);
        s.settle(2000);
        if let Some(act) = act {
            act(&mut s);
            settle(&mut s);
        }
        if pop != Pop::None {
            open_pop(&mut s, pop);
        }
        if let Some(live) = live {
            live(s.cx());
            s.frame();
            settle(&mut s);
        }
        take(&mut s, pop)
    }

    /// Interacted states: a toggled switch and checkbox, the second tab, a moved slider,
    /// a focus ring -- then the flip.
    pub fn interact(s: &mut S) {
        s.tap("#swo");
        s.tap("#cb");
        s.tap_at(850.0, 25.0); // the second tab
        s.tap_at(380.0, 22.0); // the slider, moved
        s.key(rdil_ui::keys::Key_Tab, 0, ""); // a focus ring somewhere
    }

    rdil_test!(Ctl1124Theme, light_then_dark_is_dark, {
        let want = shoot(true, &[], Pop::None, false);
        let got = shoot(false, &[true], Pop::None, false);
        compare!(compare_shots(&want, &got, "L->D"), 0);
    });

    rdil_test!(Ctl1124Theme, dark_then_light_is_light, {
        let want = shoot(false, &[], Pop::None, false);
        let got = shoot(true, &[false], Pop::None, false);
        compare!(compare_shots(&want, &got, "D->L"), 0);
    });

    rdil_test!(Ctl1124Theme, round_trip_is_light, {
        let want = shoot(false, &[], Pop::None, false);
        let got = shoot(false, &[true, false], Pop::None, false);
        compare!(compare_shots(&want, &got, "L->D->L"), 0);
    });

    rdil_test!(Ctl1124Theme, combo_open_through_flip, {
        let want = shoot(true, &[], Pop::Combo, false);
        let got = shoot(false, &[true], Pop::Combo, true);
        compare!(compare_shots(&want, &got, "combo"), 0);
    });

    rdil_test!(Ctl1124Theme, menu_open_through_flip, {
        let want = shoot(true, &[], Pop::MenuP, false);
        let got = shoot(false, &[true], Pop::MenuP, true);
        compare!(compare_shots(&want, &got, "menu"), 0);
    });

    rdil_test!(Ctl1124Theme, dialog_open_through_flip, {
        let want = shoot(true, &[], Pop::Dlg, false);
        let got = shoot(false, &[true], Pop::Dlg, true);
        compare!(compare_shots(&want, &got, "dialog"), 0);
    });

    rdil_test!(Ctl1124Theme, combo_opened_after_flip, {
        let want = shoot(true, &[], Pop::Combo, false);
        let got = shoot(false, &[true], Pop::Combo, false);
        compare!(compare_shots(&want, &got, "combo-after"), 0);
    });

    rdil_test!(Ctl1124Theme, menu_opened_after_flip, {
        let want = shoot(true, &[], Pop::MenuP, false);
        let got = shoot(false, &[true], Pop::MenuP, false);
        compare!(compare_shots(&want, &got, "menu-after"), 0);
    });

    rdil_test!(Ctl1124Theme, sanity_dark_differs_from_light, {
        let a = shoot(true, &[], Pop::None, false);
        let b = shoot(false, &[], Pop::None, false);
        println!("grab {}x{}", a.all.w, a.all.h);
        compare_gt!(compare_shots(&a, &b, "sanity"), 20);
    });

    // scrimOpacity and dim changed while the dialog is up show at once.
    rdil_test!(Ctl1124Theme, dialog_scrim_follows_while_open, {
        let mut s = screen(|_| {});
        s.settle(2000);
        let bare = px(&s.grab(), 5, 995);
        open_pop(&mut s, Pop::Dlg);
        let dim1 = px(&s.grab(), 5, 995);
        verify2!(dim1 != bare, "the open dialog dims the page");
        call(&mut s, |k, cx, c, up| k.fn_dim_more(cx, c, up));
        s.settle(2000);
        let dim2 = px(&s.grab(), 5, 995);
        println!("bare {bare:08x} dim {dim1:08x} more {dim2:08x}");
        verify2!(dim2 != dim1, "a new scrimOpacity shows while it is up");
        call(&mut s, |k, cx, c, up| k.fn_no_dim(cx, c, up));
        s.settle(2000);
        let dim3 = px(&s.grab(), 5, 995);
        compare!(dim3, bare);
    });

    rdil_test!(Ctl1124Theme, accent_live_is_accent_built, {
        let want = shoot2(accent_on, None, None, Pop::None);
        let got = shoot2(|_| {}, None, Some(accent_on), Pop::None);
        compare!(compare_shots(&want, &got, "accent"), 0);
    });

    rdil_test!(Ctl1124Theme, accent_live_with_popups, {
        for (p, name) in [(Pop::Combo, "accent-combo"), (Pop::MenuP, "accent-menu"), (Pop::Dlg, "accent-dialog")] {
            let want = shoot2(accent_on, None, None, p);
            let got = shoot2(|_| {}, None, Some(accent_on), p);
            compare!(compare_shots(&want, &got, name), 0);
        }
    });

    rdil_test!(Ctl1124Theme, interacted_then_dark, {
        let want = shoot2(|cx| T::set_dark(cx, true), Some(interact), None, Pop::None);
        let got = shoot2(|_| {}, Some(interact), Some(|cx| T::set_dark(cx, true)), Pop::None);
        compare!(compare_shots(&want, &got, "interacted"), 0);
    });
}

// ---- Ctl1124Resize ----

mod resize {
    use super::*;

    pub type P = Review1124Resize;
    pub type S = Screen<P>;

    pub fn screen(w: f32, h: f32) -> S {
        use_face();
        Screen::with_setup(ScreenOptions { width: w, height: h, scale: 1.0, ..Default::default() }, |cx| rdil_ui::screen::set_size(cx, w, h))
    }

    pub struct Node {
        pub path: String,
        pub f: Rect,
        pub vis: bool,
    }

    pub fn walk(cx: &Cx, it: ItemId, path: &str, out: &mut Vec<Node>) {
        let kind = cx.tree.get(it).map(|n| format!("{:?}", std::mem::discriminant(&n.kind))).unwrap_or_default();
        let vis = cx.tree.effective_visible(it);
        out.push(Node { path: format!("{path}:{kind}"), f: cx.tree.frame(it), vis });
        if !vis {
            return;
        }
        for (i, k) in (0..).map_while(|i| cx.tree.child_at(it, i)).enumerate() {
            walk(cx, k, &format!("{path}/{i}"), out);
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    pub enum Pop {
        None,
        Combo,
        MenuP,
        Dlg,
        PopP,
        DrawerP,
        Msg,
    }

    pub const POPS: [(Pop, &str); 6] = [(Pop::Combo, "combo"), (Pop::MenuP, "menu"), (Pop::Dlg, "dialog"), (Pop::PopP, "popup"), (Pop::DrawerP, "drawer"), (Pop::Msg, "message")];

    pub struct Shot {
        pub page: Vec<Node>,
        pub popf: Rect,
        #[cfg(feature = "grab")]
        pub img: rdil_test::grab::Bitmap,
    }

    pub fn open_pop(s: &mut S, p: Pop) {
        match p {
            Pop::Combo => call(s, |k, cx, c, up| k.fn_open_combo(cx, c, up)),
            Pop::MenuP => call(s, |k, cx, c, up| k.fn_open_menu(cx, c, up)),
            Pop::Dlg => call(s, |k, cx, c, up| k.fn_open_dialog(cx, c, up)),
            Pop::PopP => call(s, |k, cx, c, up| k.fn_open_popup(cx, c, up)),
            Pop::DrawerP => call(s, |k, cx, c, up| k.fn_open_drawer(cx, c, up)),
            Pop::Msg => call(s, |k, cx, c, up| k.fn_open_msg(cx, c, up)),
            Pop::None => {}
        }
        s.idle(3000);
        s.frames(3);
    }

    pub fn shoot(w0: f32, h0: f32, w1: f32, h1: f32, p: Pop, pop_first: bool) -> Shot {
        let mut s = screen(w0, h0);
        s.frames(3);
        s.idle(3000);
        s.frames(3);
        if pop_first && p != Pop::None {
            open_pop(&mut s, p);
        }
        if w1 != w0 || h1 != h0 {
            s.set_size(w1, h1);
            s.frames(3);
            s.idle(3000);
            s.frames(3);
        }
        if !pop_first && p != Pop::None {
            open_pop(&mut s, p);
        }
        let mut page = Vec::new();
        let root = s.root();
        walk(s.cx(), root, "", &mut page);
        let popf = if p == Pop::None { Rect::default() } else { top_frame(s.cx()) };
        Shot {
            page,
            popf,
            #[cfg(feature = "grab")]
            img: s.grab(),
        }
    }

    fn near(a: Rect, b: Rect) -> bool {
        (a.x - b.x).abs() < 0.6 && (a.y - b.y).abs() < 0.6 && (a.w - b.w).abs() < 0.6 && (a.h - b.h).abs() < 0.6
    }

    pub fn compare_shots(want: &Shot, got: &Shot, what: &str) -> i32 {
        let mut bad = 0;
        if want.page.len() != got.page.len() {
            println!("  {what}: {} items built, {} after resize", want.page.len(), got.page.len());
            bad += 1;
        }
        let mut shown = 0;
        for (a, b) in want.page.iter().zip(&got.page) {
            let empty = a.f.w == 0.0 && a.f.h == 0.0 && b.f.w == 0.0 && b.f.h == 0.0;
            if a.path != b.path || a.vis != b.vis || (a.vis && !empty && !near(a.f, b.f)) {
                if shown < 12 {
                    println!("  {what}: {} vis {} {:.1},{:.1} {:.1}x{:.1} | got {} vis {} {:.1},{:.1} {:.1}x{:.1}", a.path, a.vis, a.f.x, a.f.y, a.f.w, a.f.h, b.path, b.vis, b.f.x, b.f.y, b.f.w, b.f.h);
                }
                shown += 1;
                bad += 1;
            }
        }
        #[cfg(feature = "grab")]
        {
            let (a, b) = (&want.img, &got.img);
            if a.ok() && b.ok() && a.w == b.w && a.h == b.h {
                let differ = a.rgba.chunks(4).zip(b.rgba.chunks(4)).filter(|(p, q)| (0..4).any(|k| (i32::from(p[k]) - i32::from(q[k])).abs() > 3)).count();
                if differ > 0 {
                    let first = a.rgba.chunks(4).zip(b.rgba.chunks(4)).position(|(p, q)| (0..4).any(|k| (i32::from(p[k]) - i32::from(q[k])).abs() > 3)).unwrap_or(0) as i32;
                    println!("  {what}: {differ} px differ, first at {},{}", first % a.w, first / a.w);
                    bad += 1;
                }
            }
        }
        if !near(want.popf, got.popf) {
            let (a, b) = (want.popf, got.popf);
            println!("  {what}: popup {:.1},{:.1} {:.1}x{:.1} | got {:.1},{:.1} {:.1}x{:.1}", a.x, a.y, a.w, a.h, b.x, b.y, b.w, b.h);
            bad += 1;
        }
        bad
    }

    pub const BW: f32 = 900.0;
    pub const BH: f32 = 700.0;
    pub const SW: f32 = 400.0;
    pub const SH: f32 = 360.0;
}

rdil_test!(Ctl1124Resize, shrink_page, {
    use resize::*;
    compare!(compare_shots(&shoot(SW, SH, SW, SH, Pop::None, false), &shoot(BW, BH, SW, SH, Pop::None, false), "shrink"), 0);
});

rdil_test!(Ctl1124Resize, grow_page, {
    use resize::*;
    compare!(compare_shots(&shoot(BW, BH, BW, BH, Pop::None, false), &shoot(SW, SH, BW, BH, Pop::None, false), "grow"), 0);
});

rdil_test!(Ctl1124Resize, turn_page, {
    use resize::*;
    compare!(compare_shots(&shoot(BH, BW, BH, BW, Pop::None, false), &shoot(BW, BH, BH, BW, Pop::None, false), "turn"), 0);
});

rdil_test!(Ctl1124Resize, popups_through_shrink, {
    use resize::*;
    let bad: i32 = POPS.iter().map(|&(p, n)| compare_shots(&shoot(SW, SH, SW, SH, p, false), &shoot(BW, BH, SW, SH, p, true), n)).sum();
    compare!(bad, 0);
});

rdil_test!(Ctl1124Resize, popups_through_grow, {
    use resize::*;
    let bad: i32 = POPS.iter().map(|&(p, n)| compare_shots(&shoot(BW, BH, BW, BH, p, false), &shoot(SW, SH, BW, BH, p, true), n)).sum();
    compare!(bad, 0);
});

rdil_test!(Ctl1124Resize, popups_after_shrink, {
    use resize::*;
    let bad: i32 = POPS.iter().map(|&(p, n)| compare_shots(&shoot(SW, SH, SW, SH, p, false), &shoot(BW, BH, SW, SH, p, false), n)).sum();
    compare!(bad, 0);
});

rdil_test!(Ctl1124Resize, sanity_sizes_differ, {
    use resize::*;
    let a = shoot(SW, SH, SW, SH, Pop::Msg, false);
    let b = shoot(BW, BH, BW, BH, Pop::Msg, false);
    println!("msg popup small {:.0}x{:.0} big {:.0}x{:.0}", a.popf.w, a.popf.h, b.popf.w, b.popf.h);
    rdil_test::compare_gt!(compare_shots(&a, &b, "sanity"), 5);
});

// ---- Ctl1124Edge ----

fn inside(f: Rect) -> bool {
    f.w > 1.0 && f.h > 1.0 && f.x >= -0.5 && f.y >= -0.5 && f.x + f.w <= 600.5 && f.y + f.h <= 500.5
}

rdil_test!(Ctl1124Edge, popups_stay_on_screen, {
    type S = Screen<Review1124Edge>;
    let settle = |s: &mut S| {
        s.frames(3);
        s.idle(1500);
        s.frames(5);
    };
    let xs = [0.0f32, 2.0, 225.0, 450.0, 560.0, 598.0];
    let ys = [0.0f32, 2.0, 230.0, 400.0, 452.0, 498.0];
    let mut bad = 0;
    for &x in &xs {
        for &y in &ys {
            use_face();
            let mut s: S = Screen::with(ScreenOptions { width: 600.0, height: 500.0, scale: 1.0, ..Default::default() });
            s.between(|k, cx, c| k.set_px(cx, c, f64::from(x)));
            s.between(|k, cx, c| k.set_py(cx, c, f64::from(y)));
            settle(&mut s);
            let (co, tbr) = (s.rect("#co"), s.rect("#tb"));
            call(&mut s, |k, cx, c, up| k.fn_open_combo(cx, c, up));
            settle(&mut s);
            let f = top_frame(s.cx());
            let c_ok = inside(f) && f.x < co.x + co.w && f.x + f.w > co.x;
            if !c_ok || (x <= 450.0 && y <= 452.0 && !inside(co)) {
                println!("  combo at {x},{y} (box {:.1},{:.1} {:.1}x{:.1}): list {:.1},{:.1} {:.1}x{:.1}", co.x, co.y, co.w, co.h, f.x, f.y, f.w, f.h);
                bad += i32::from(!c_ok);
            }
            call(&mut s, |k, cx, c, up| k.fn_close_all(cx, c, up));
            settle(&mut s);
            call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
            settle(&mut s);
            let f = top_frame(s.cx());
            // At the point, or moved in to the screen's margin (it moves a top-level Menu, it
            // does not flip it).
            let mx = (f.x - x).abs() < 1.0 || f.x <= 17.0 || f.x + f.w >= 600.0 - 17.0;
            let my = (f.y - y).abs() < 1.0 || f.y <= 17.0 || f.y + f.h >= 500.0 - 17.0;
            if !inside(f) || !mx || !my {
                println!("  menu at {x},{y}: {:.1},{:.1} {:.1}x{:.1}", f.x, f.y, f.w, f.h);
                bad += 1;
            }
            call(&mut s, |k, cx, c, up| k.fn_close_all(cx, c, up));
            settle(&mut s);
            call(&mut s, |k, cx, c, up| k.fn_open_pop(cx, c, up));
            settle(&mut s);
            let f = top_frame(s.cx());
            if !inside(f) {
                println!("  popup at {x},{y}: {:.1},{:.1} {:.1}x{:.1}", f.x, f.y, f.w, f.h);
                bad += 1;
            }
            call(&mut s, |k, cx, c, up| k.fn_close_all(cx, c, up));
            settle(&mut s);
            call(&mut s, |k, cx, c, up| k.fn_show_tip(cx, c, up));
            s.frames(5);
            let f = top_frame(s.cx());
            let dy = if f.y > tbr.y + tbr.h { f.y - (tbr.y + tbr.h) } else if f.y + f.h < tbr.y { tbr.y - (f.y + f.h) } else { 0.0 };
            if !inside(f) || dy > 24.0 || !(f.x < tbr.x + tbr.w + 300.0 && f.x + f.w > tbr.x - 300.0) {
                println!("  tip at {x},{y} (button {:.1},{:.1} {:.1}x{:.1}): {:.1},{:.1} {:.1}x{:.1}", tbr.x, tbr.y, tbr.w, tbr.h, f.x, f.y, f.w, f.h);
                bad += 1;
            }
            call(&mut s, |k, cx, c, up| k.fn_close_all(cx, c, up));
            settle(&mut s);
        }
    }
    compare!(bad, 0);
});

rdil_test_main!();
