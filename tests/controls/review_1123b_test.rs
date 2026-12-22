//! Controls review 2026-11-23b (DIL's tests/controls-core/review_1123b_probe_dtest.cpp):
//! DatePicker / DatePickerDialog, AutocompleteField, BottomSheet and LargeTopAppBar, one
//! check per finding, against screens/review-1123b-probe.dil. The month title's picture
//! check needs `--features grab`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::review_1123b_probe::Review1123bProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::{ControlModifier, Key_A, Key_Down, Key_PageDown, Key_Right};

type P = Review1123bProbe;
type S = Screen<P>;

/// The regular face alone, as the default: a 600 weight is that face thickened, which is
/// where a box as wide as its text elided on a tie.
fn screen() -> S {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if face.is_some() {
        rdil_render::font::set_default(face, 16.0);
    }
    Screen::with(ScreenOptions { width: 1000.0, height: 760.0, scale: 1.0, ..Default::default() })
}

fn tap_a_day(s: &mut S) {
    let g = s.rect("#single/pages");
    s.tap_at(g.x + g.w * (3.5 / 7.0), g.y + g.h * 0.55);
    s.frames(2);
}

fn run(s: &mut S, f: fn(&mut P, &mut rdil_ui::Cx, &rdil_ui::Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

// The years' arrows turn the page; the keys' year should go along.
rdil_test!(Ctl1123b, year_page_buttons_take_the_ring, {
    let mut s = screen();
    s.frames(2);
    tap_a_day(&mut s);
    run(&mut s, |k, cx, c, up| k.fn_open_years(cx, c, up));
    s.frames(2);
    verify!(s.years());
    let base = s.year_base();
    s.tap("#single/prevButton");
    s.frames(2);
    println!("base {base} -> {}, cursor {}", s.year_base(), s.year_cursor());
    compare!(s.year_base(), base - 16);
    s.key(Key_Right, 0, "");
    s.frames(2);
    println!("after Right: base {} cursor {}", s.year_base(), s.year_cursor());
    // The page the person turned to stays.
    compare!(s.year_base(), base - 16);
});

// Page Down past the last year allowed goes to that year.
rdil_test!(Ctl1123b, year_keys_stop_at_the_limit, {
    let mut s = screen();
    s.frames(2);
    tap_a_day(&mut s);
    run(&mut s, |k, cx, c, up| k.fn_open_years(cx, c, up));
    s.frames(2);
    s.key(Key_PageDown, 0, ""); // 2026 + 16 = 2042, past 2040
    s.frames(2);
    println!("after PageDown: cursor {}", s.year_cursor());
    compare!(s.year_cursor(), 2040);
});

// Today pressed while a typed date waits in its field: OK gives today.
rdil_test!(Ctl1123b, today_beats_untaken_text, {
    let mut s = screen();
    s.frames(2);
    run(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(20);
    s.tap("#dlg/picker/modeButton");
    s.frames(3);
    s.tap("#dlg/picker/field1");
    s.frames(2);
    s.key(Key_A, ControlModifier, "");
    s.type_text("2026-12-25");
    s.frames(2);
    // Today is the dialog's own button, right under the picker.
    let pk = s.rect("#dlg/picker");
    s.tap_at(pk.x + 30.0, pk.y + pk.h + 4.0 + 20.0);
    s.frames(3);
    verify!(s.dlg_text() == s.today()); // the button was hit
    println!("after Today: {} (today {})", s.dlg_text(), s.today());
    run(&mut s, |k, cx, c, up| k.fn_accept_dialog(cx, c, up));
    s.frames(20);
    println!("accepted: {}", s.dlg_text());
    compare!(s.dlg_text().to_string(), s.today().to_string());
});

// Now with showSeconds off: whole minutes.
rdil_test!(Ctl1123b, now_without_seconds, {
    let mut s = screen();
    s.frames(2);
    run(&mut s, |k, cx, c, up| k.fn_now_dialog_t(cx, c, up));
    s.frames(2);
    println!("seconds {} ms {}", s.dlg_t_seconds(), s.dlg_t_millis());
    compare!(s.dlg_t_seconds(), 0);
    compare!(s.dlg_t_millis(), 0);
});

// The arrows walk the list while the mouse rests on it.
rdil_test!(Ctl1123b, arrows_under_a_resting_mouse, {
    let mut s = screen();
    s.frames(2);
    s.tap("#ac");
    s.frames(2);
    s.type_text("r");
    s.frames(5);
    verify!(s.auto_open());
    println!("count {}", s.auto_count());
    let f = s.rect("#ac");
    // The mouse comes to rest on the second row or so.
    s.hover(f.x + 60.0, f.y + f.h + 70.0);
    s.frames(3);
    let rest = s.auto_hi();
    println!("mouse rests on row {rest}");
    let (mut last, mut walked) = (rest, true);
    for i in 0..14 {
        s.key(Key_Down, 0, "");
        s.frames(3);
        println!("Down {}: row {}", i + 1, s.auto_hi());
        if s.auto_hi() != last + 1 {
            walked = false;
        }
        last = s.auto_hi();
    }
    verify!(walked);
    // The pointer moving still lights the row under it.
    let before = s.auto_hi();
    s.hover(f.x + 60.0, f.y + f.h + 30.0);
    s.frames(3);
    println!("pointer moved: row {before} -> {}", s.auto_hi());
    verify!(s.auto_hi() != before);
});

// A drag stops at the highest detent, and a sheet at rest asks for nothing.
rdil_test!(Ctl1123b, sheet_drag_and_rest, {
    let mut s = screen();
    s.frames(2);
    run(&mut s, |k, cx, c, up| k.fn_open_sheet(cx, c, up));
    s.frames(40);
    let top = s.sheet_top();
    println!("sheet {:.1}, highest {top:.1}", s.sheet_h());
    // At rest: how often would a sleeping host be woken in 5 s?
    verify!(s.settle(2000));
    let mut wakes = 0;
    for _ in 0..400 {
        // what the last frame asked for (each frame takes the tree's wants into the context)
        let Some(ms) = s.cx().frame_wanted_in() else { break };
        wakes += 1;
        if ms > 0.0 {
            s.idle(250);
        }
        s.frame();
        if wakes >= 20 {
            break;
        }
    }
    println!("wake-ups at rest (cap 20): {wakes}");
    // The handle dragged up 300 dp.
    let x = 500.0;
    let y0 = 760.0 - s.sheet_h() as f32 + 8.0;
    s.press(0, x, y0);
    for i in 1..=15 {
        s.pointer_move(0, x, y0 - 20.0 * i as f32);
    }
    println!("dragged: sheet {:.1}, highest {top:.1}", s.sheet_h());
    let dragged = s.sheet_h();
    s.release(0, x, y0 - 300.0);
    s.frames(40);
    // The detents written while it is open.
    run(&mut s, |k, cx, c, up| k.fn_sheet_detents(cx, c, up));
    s.frames(40);
    println!("detents [0.2]: sheet {:.1}, highest {:.1}", s.sheet_h(), s.sheet_top());
    verify!(dragged <= top + 0.5);
    compare!(wakes, 0);
    // The sheet follows its new detents.
    verify!(s.sheet_h() < s.sheet_top() + 0.5 && s.sheet_h() > s.sheet_top() - 0.5);
});

// A list that comes while the sheet is up takes part, with no polling.
rdil_test!(Ctl1123b, sheet_finds_a_late_list, {
    let mut s = screen();
    s.frames(2);
    run(&mut s, |k, cx, c, up| k.fn_open_sheet2(cx, c, up));
    s.frames(40);
    verify!(!s.sheet2_has_list());
    s.between(|k, cx, c| k.set_late_list(cx, c, true));
    s.frames(3);
    verify!(s.sheet2_has_list());
});

// The title shows the whole "November 2026" at the default size.
rdil_test!(Ctl1123b, month_title_whole, {
    let mut s = screen();
    s.frames(3);
    let (a, b) = (s.rect("#single/monthLabel"), s.rect("#timed/monthLabel"));
    println!("title {:.1} (wide picker {:.1})", a.w, b.w);
    verify!(a.w + 0.5 >= b.w);
    // Drawn whole: the last glyph is "6", with ink in the upper half of the line, where an
    // ellipsis has none.
    #[cfg(feature = "grab")]
    {
        let bm = s.grab_of("#single/monthLabel");
        let mut top_ink = 0;
        for y in 0..bm.h / 2 {
            for x in (bm.w - 8).max(0)..bm.w {
                let i = ((y * bm.w + x) * 4) as usize;
                if u32::from(bm.rgba[i]) + u32::from(bm.rgba[i + 1]) + u32::from(bm.rgba[i + 2]) < 300 {
                    top_ink += 1;
                }
            }
        }
        println!("title {}x{}, ink in its top-right corner {top_ink}", bm.w, bm.h);
        verify!(top_ink > 0);
    }
});

// The wheel and a swipe turn the month; a tap still picks.
rdil_test!(Ctl1123b, wheel_and_swipe_turn_the_month, {
    let mut s = screen();
    s.frames(2);
    let g = s.rect("#single/pages");
    let m0 = s.single_month();
    s.wheel(g.x + g.w * 0.5, g.y + g.h * 0.5, 0.0, -1.0);
    s.frames(2);
    println!("wheel down: month {m0} -> {}", s.single_month());
    compare!(s.single_month(), (m0 + 1) % 12);
    s.wheel(g.x + g.w * 0.5, g.y + g.h * 0.5, 0.0, 1.0);
    s.frames(2);
    compare!(s.single_month(), m0);
    s.swipe_at(g.x + g.w * 0.7, g.y + g.h * 0.6, -150.0, 0.0, 200);
    s.frames(20);
    println!("swipe left: month {}", s.single_month());
    compare!(s.single_month(), (m0 + 1) % 12);
    s.swipe_at(g.x + g.w * 0.3, g.y + g.h * 0.6, 150.0, 0.0, 200);
    s.frames(20);
    compare!(s.single_month(), m0);
    let before = s.single_text().to_string();
    tap_a_day(&mut s);
    println!("tap: {before} -> {}", s.single_text());
    verify!(s.single_text() != before);
});

// A new scrollBehavior or size keeps the offset inside the new range.
rdil_test!(Ctl1123b, bar_offset_follows_its_range, {
    let mut s = screen();
    s.frames(2);
    run(&mut s, |k, cx, c, up| k.fn_collapse_bar(cx, c, up));
    s.frames(30);
    println!("collapsed: offset {:.1} range {:.1}", s.bar_offset(), s.bar_range());
    run(&mut s, |k, cx, c, up| k.fn_medium_bar(cx, c, up));
    s.frames(3);
    println!("medium: offset {:.1} range {:.1}", s.bar_offset(), s.bar_range());
    verify!(s.bar_offset() <= s.bar_range() + 0.01);
    run(&mut s, |k, cx, c, up| k.fn_pin_bar(cx, c, up));
    s.frames(3);
    compare!(s.bar_offset(), 0.0);
});

// A picker with the time, given no width: the full spin boxes, not the phone's compact
// ones.
rdil_test!(Ctl1123b, time_row_at_its_own_width, {
    let mut s = screen();
    s.frames(3);
    println!("timed: width {:.1} cellW {:.1} stacked {} box {:.1}, a SpinBox's own {:.1}", s.timed_width(), s.timed_cell_w(), s.timed_stacked(), s.timed_box(), s.spin_natural());
    println!("wide: stacked {} box {:.1}", s.wide_stacked(), s.wide_box());
    // Its own width: compact boxes, the row inside the picker.
    verify!(s.timed_stacked());
    let (pk, sp) = (s.rect("#timed"), s.rect("#timed/spin"));
    verify!(sp.x + sp.w <= pk.x + pk.w + 0.5);
    // Room for full boxes: full ones, each as wide as a SpinBox wants.
    verify!(!s.wide_stacked());
    verify!(s.wide_box() + 0.5 >= s.spin_natural());
    let (wp, ws) = (s.rect("#wide"), s.rect("#wide/spin"));
    verify!(ws.x + ws.w <= wp.x + wp.w + 0.5);
});

rdil_test_main!();
