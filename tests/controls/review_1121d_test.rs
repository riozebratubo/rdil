//! Controls review 26 (2026-11-21, fourth pass) fixes: DIL's
//! tests/regress/controls-1121d/controls_1121d_dtest.cpp against
//! screens/controls-1121d-probe.dil. The pickers are faked with a PickHost, as DIL's
//! driver fakes its pick hooks; the hover-veil case looks at pictures (`--features grab`).

use std::cell::RefCell;
use std::rc::Rc;

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, compare_near, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::controls_1121d_probe::Controls1121dProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::pick::{self, FolderRequest, OpenRequest, PickHost, PickResult, SaveRequest};
use rdil_ui::{Ctx, Cx};

type P = Controls1121dProbe;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 600.0, height: 600.0, scale: 1.0, ..Default::default() });
    s.frames(2);
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

/// Two fingers about (200, 200), `from` and then `to` dp either side of it.
fn spread(s: &mut S, from: f32, to: f32, press_first: bool, steps: i32) {
    if press_first {
        s.press(1, 200.0 - from, 200.0);
        s.press(2, 200.0 + from, 200.0);
    }
    for i in 1..=steps {
        let d = from + (to - from) * i as f32 / steps as f32;
        s.pointer_move(1, 200.0 - d, 200.0);
        s.pointer_move(2, 200.0 + d, 200.0);
    }
}

fn lift(s: &mut S, at: f32) {
    s.release(1, 200.0 - at, 200.0);
    s.release(2, 200.0 + at, 200.0);
    s.frames(2);
}

// ---- 1. PinchHandler limits on a scaled target ------------------------------
rdil_test!(R26Pinch, a_scaled_target_stops_at_the_limit_and_comes_straight_back, {
    let mut s = screen();
    compare_near!(s.zoom(), 2.0, 0.001);
    spread(&mut s, 20.0, 80.0, true, 12);
    verify!(s.pinching());
    compare_near!(s.zoom(), 4.0, 0.05);
    spread(&mut s, 80.0, 60.0, false, 12);
    compare_near!(s.zoom(), 3.0, 0.1);
    lift(&mut s, 60.0);
    verify!(!s.pinching());
});

rdil_test!(R26Pinch, a_reset_scale_zooms_again, {
    let mut s = screen();
    spread(&mut s, 20.0, 80.0, true, 12);
    lift(&mut s, 80.0);
    compare_near!(s.zoom(), 4.0, 0.05);
    call(&mut s, |k, cx, c, up| k.fn_reset_zoom(cx, c, up));
    s.frames(2);
    compare_near!(s.zoom(), 1.0, 0.001);
    spread(&mut s, 20.0, 40.0, true, 12);
    compare_near!(s.zoom(), 2.0, 0.1);
    lift(&mut s, 40.0);
});

rdil_test!(R26Pinch, the_lower_limit_is_held_the_same_way, {
    let mut s = screen();
    spread(&mut s, 80.0, 10.0, true, 20); // an eighth: 2 / 8 -> held at 0.5
    compare_near!(s.zoom(), 0.5, 0.02);
    spread(&mut s, 10.0, 20.0, false, 12); // doubled from there
    compare_near!(s.zoom(), 1.0, 0.05);
    lift(&mut s, 20.0);
});

// ---- 2-5. FileDialog's answers ------------------------------------------------

/// What the fake pickers were last asked, and the ticket to answer.
#[derive(Default)]
struct Asked {
    open: Option<OpenRequest>,
    save: Option<SaveRequest>,
    ticket: u32,
}
struct Fake(Rc<RefCell<Asked>>);
impl PickHost for Fake {
    fn open_file(&mut self, req: &OpenRequest, ticket: u32) -> bool {
        let mut a = self.0.borrow_mut();
        (a.open, a.ticket) = (Some(req.clone()), ticket);
        true
    }
    fn save_file(&mut self, req: &SaveRequest, ticket: u32) -> bool {
        let mut a = self.0.borrow_mut();
        (a.save, a.ticket) = (Some(req.clone()), ticket);
        true
    }
    fn pick_folder(&mut self, _: &FolderRequest, _: u32) -> bool {
        false
    }
}

fn faked(s: &mut S) -> Rc<RefCell<Asked>> {
    let asked = Rc::new(RefCell::new(Asked::default()));
    pick::set_host(s.cx(), Some(Box::new(Fake(asked.clone()))));
    asked
}

fn answer(s: &mut S, asked: &Rc<RefCell<Asked>>, r: PickResult) {
    let t = asked.borrow().ticket;
    pick::answer(s.cx(), t, r);
}

rdil_test!(R26FileDialog, no_dialog_says_so_in_error_string, {
    let mut s = screen();
    pick::set_host(s.cx(), None);
    call(&mut s, |k, cx, c, up| k.fn_open_one(cx, c, up));
    s.frames(2);
    compare!(s.fd_rejected(), 1);
    compare!(s.fd_error(), "this platform has no file dialog");
});

rdil_test!(R26FileDialog, open_files_hands_back_every_file, {
    let mut s = screen();
    let asked = faked(&mut s);
    call(&mut s, |k, cx, c, up| k.fn_open_many(cx, c, up));
    verify!(asked.borrow().open.as_ref().is_some_and(|q| q.multiple));
    answer(&mut s, &asked, PickResult { ok: true, paths: vec!["C:\\a.adbk".into(), "C:\\b.adbk".into(), "C:\\c.adbk".into()], ..Default::default() });
    s.frames(3);
    compare!(s.fd_accepted(), 1);
    compare!(s.fd_file(), "C:\\a.adbk");
    compare!(s.fd_count(), 3);
    compare!(s.fd_last(), "C:\\c.adbk");
    compare!(s.fd_error(), "");
    // The app writes selectedFile: the list follows it.
    s.call_with(|k, cx, c| k.fn_pick_name(cx, c, &mut NoUp, "D:\\other.adbk".into()));
    s.frames(2);
    compare!(s.fd_count(), 1);
    compare!(s.fd_last(), "D:\\other.adbk");
    // OpenFile asks for one again.
    call(&mut s, |k, cx, c, up| k.fn_open_one(cx, c, up));
    verify!(asked.borrow().open.as_ref().is_some_and(|q| !q.multiple));
});

rdil_test!(R26FileDialog, a_save_without_source_asks_with_the_suffix_and_reports_errors, {
    let mut s = screen();
    let asked = faked(&mut s);
    call(&mut s, |k, cx, c, up| k.fn_save_no_source(cx, c, up));
    let q = asked.borrow().save.clone().unwrap_or_default();
    compare!(q.default_suffix, "adbk");
    compare!(q.suggested_name, "deck-2026.adbk");
    verify!(q.source_path.is_empty());
    answer(&mut s, &asked, PickResult { error: "cannot write X".into(), ..Default::default() });
    s.frames(3);
    compare!(s.fd_rejected(), 1);
    compare!(s.fd_error(), "cannot write X");
    // A good answer clears it.
    call(&mut s, |k, cx, c, up| k.fn_save_no_source(cx, c, up));
    answer(&mut s, &asked, PickResult { ok: true, path: "C:\\deck-2026.adbk".into(), ..Default::default() });
    s.frames(3);
    compare!(s.fd_accepted(), 1);
    compare!(s.fd_file(), "C:\\deck-2026.adbk");
    compare!(s.fd_error(), "");
});

// ---- 6. the hover veil on a field square at its foot -------------------------
#[cfg(feature = "grab")]
rdil_test!(R26Field, the_hover_veil_reaches_the_square_bottom_corners, {
    use rdil_test::compare_le;
    let mut s = screen();
    let r = s.rect("#hoverField");
    s.hover(10.0, 500.0);
    s.frames(10);
    let rest = s.grab().crop(r.x, r.y, r.w, r.h);
    s.hover(r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.frames(30);
    let hot = s.grab().crop(r.x, r.y, r.w, r.h);
    verify!(rest.ok() && hot.ok() && rest.w == hot.w && rest.h == hot.h);
    let px = |b: &rdil_test::grab::Bitmap, x: i32, y: i32| {
        let i = ((y * b.w + x) * 4) as usize;
        [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2], b.rgba[i + 3]]
    };
    let diff = |a: [u8; 4], b: [u8; 4]| (0..3).map(|i| (i32::from(a[i]) - i32::from(b[i])).abs()).sum::<i32>();
    // Just above the line (1 dp), in the corner, outside a 4 dp curve.
    let (cx, cy, ix, iy) = (0, rest.h - 2, rest.w / 2, rest.h - 2);
    // A round-cornered box (or one with a rim) has nothing of its fill there: not this case.
    if px(&rest, cx, cy)[3] < 128 || diff(px(&rest, cx, cy), px(&rest, ix, iy)) > 6 {
        return;
    }
    let inside = diff(px(&rest, ix, iy), px(&hot, ix, iy));
    let corner = diff(px(&rest, cx, cy), px(&hot, cx, cy));
    verify!(inside > 6);
    compare_le!((inside - corner).abs(), 4);
});

// ---- 7. Drawer focus ----------------------------------------------------------
rdil_test!(R26Drawer, shut_with_an_editor_focused_it_gives_the_keys_back, {
    let mut s = screen();
    verify!(s.page_focus());
    call(&mut s, |k, cx, c, up| k.fn_open_drawer(cx, c, up));
    s.advance(500); // a focused field's caret blinks for good: settle() never ends
    verify!(s.drawer_open());
    call(&mut s, |k, cx, c, up| k.fn_focus_drawer_field(cx, c, up));
    s.frames(2);
    verify!(s.drawer_focus());
    s.type_text("d");
    s.frames(2);
    compare!(s.drawer_text(), "d");
    call(&mut s, |k, cx, c, up| k.fn_close_drawer(cx, c, up));
    s.advance(500);
    compare_near!(s.drawer_pos(), 0.0, 0.001);
    verify!(!s.drawer_focus());
    s.type_text("p");
    s.frames(2);
    compare!(s.drawer_text(), "d");
    compare!(s.page_text(), "p");
    verify!(s.page_focus());
});

rdil_test_main!();
