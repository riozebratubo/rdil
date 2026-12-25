//! Controls review 2026-11-23d (DIL's tests/controls-core/review_1123d_probe_dtest.cpp),
//! against screens/review-1123d-probe.dil: controls destroyed while active, rows and
//! children going while in use, and what a control is given changing under a press. One
//! picture check (pages_go_while_shown) needs `--features grab`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::editable_tool_bar_model::EditableToolBarItem;
use rdil_test_controls::style::review_1123d_probe::{Review1123dChange, Review1123dLife, Review1123dShrink};
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::keys::{Key_Down, Key_Escape, Key_Left, Key_Return, Key_Right, Key_Space, Key_Tab, Key_Up};
use rdil_ui::popup::{any_open, top_frame};
use rdil_ui::{Component, Cx, Ctx};

const M: PointerDevice = PointerDevice::Mouse;
const T: PointerDevice = PointerDevice::Touch;

fn opts() -> ScreenOptions {
    ScreenOptions { width: 1000.0, height: 760.0, scale: 1.0, ..Default::default() }
}

/// DIL's press / move / release with a device: the event, then the frame that routes it.
fn ev<C: Component>(s: &mut Screen<C>, kind: InputKind, d: PointerDevice, x: f32, y: f32) {
    s.input(kind, 0, x, y, d, LEFT_BUTTON);
    s.frame();
}

fn key<C: Component>(s: &mut Screen<C>, k: i32) {
    s.key(k, 0, "");
}

fn up_now<C: Component>(s: &mut Screen<C>) -> bool {
    any_open(s.cx())
}

mod life {
    use super::*;
    pub type P = Review1123dLife;
    pub type S = Screen<P>;

    pub fn run(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
        s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
    }

    /// A screen with the drawer away (its edge would take the presses), and two frames.
    pub fn screen() -> S {
        let mut s: S = Screen::with(opts());
        s.between(|k, cx, c| k.set_show_drawer(cx, c, false));
        s.frames(2);
        s
    }

    /// After the control went: nothing left up, the keys do no harm, and a tap reaches the
    /// screen.
    pub fn after_gone(s: &mut S, what: &str) {
        s.frames(5);
        s.advance(500);
        let up = up_now(s);
        let tf = top_frame(s.cx());
        println!("{what}: popup still open {up} (top {:.0},{:.0} {:.0}x{:.0})", tf.x, tf.y, tf.w, tf.h);
        verify!(!up);
        for k in [Key_Tab, Key_Escape, Key_Down, Key_Return] {
            key(s, k);
        }
        s.frames(3);
        let before = s.taps();
        s.tap("#after");
        s.frames(3);
        println!("{what}: tap reached the screen {}", s.taps() == before + 1);
        compare!(s.taps(), before + 1);
    }
}

rdil_test!(Ctl1123d, combo_open, {
    use life::*;
    let mut s = screen();
    println!("before: {}", up_now(&mut s));
    run(&mut s, |k, cx, c, up| k.fn_open_combo(cx, c, up));
    let tf = top_frame(s.cx());
    println!("combo open at {:.0},{:.0} {:.0}x{:.0}", tf.x, tf.y, tf.w, tf.h);
    verify!(up_now(&mut s));
    s.between(|k, cx, c| k.set_show_combo(cx, c, false));
    after_gone(&mut s, "combo");
});

rdil_test!(Ctl1123d, menu_and_submenu_open, {
    use life::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    verify!(up_now(&mut s));
    for k in [Key_Down, Key_Down, Key_Right] {
        key(&mut s, k);
    }
    s.frames(5);
    let tf = top_frame(s.cx());
    println!("submenu at {:.0},{:.0} {:.0}x{:.0}", tf.x, tf.y, tf.w, tf.h);
    verify!(up_now(&mut s));
    s.between(|k, cx, c| k.set_show_menu(cx, c, false));
    after_gone(&mut s, "menu");
});

rdil_test!(Ctl1123d, dialog_open, {
    use life::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    verify!(up_now(&mut s));
    s.between(|k, cx, c| k.set_show_dialog(cx, c, false));
    after_gone(&mut s, "dialog");
});

rdil_test!(Ctl1123d, dialog_with_open_combo, {
    use life::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_open_dlg_combo(cx, c, up));
    run(&mut s, |k, cx, c, up| k.fn_open_combo2(cx, c, up));
    verify!(up_now(&mut s));
    s.between(|k, cx, c| k.set_show_dlg_combo(cx, c, false));
    after_gone(&mut s, "dialog+combo");
});

rdil_test!(Ctl1123d, drawer_open, {
    use life::*;
    let mut s: S = Screen::with(opts());
    s.frames(2);
    run(&mut s, |k, cx, c, up| k.fn_open_drawer(cx, c, up));
    s.frames(3); // still sliding in
    s.between(|k, cx, c| k.set_show_drawer(cx, c, false));
    after_gone(&mut s, "drawer");
});

rdil_test!(Ctl1123d, drawer_dragged_open, {
    use life::*;
    let mut s: S = Screen::with(opts());
    s.frames(2);
    ev(&mut s, InputKind::Press, T, 2.0, 380.0);
    for i in 1..=6 {
        ev(&mut s, InputKind::Move, T, 2.0 + 20.0 * i as f32, 380.0);
    }
    s.between(|k, cx, c| k.set_show_drawer(cx, c, false));
    s.frames(2);
    ev(&mut s, InputKind::Move, T, 160.0, 380.0);
    ev(&mut s, InputKind::Release, T, 160.0, 380.0);
    after_gone(&mut s, "drawer drag");
});

rdil_test!(Ctl1123d, popup_open, {
    use life::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_open_popup(cx, c, up));
    verify!(up_now(&mut s));
    s.between(|k, cx, c| k.set_show_popup(cx, c, false));
    after_gone(&mut s, "popup");
});

rdil_test!(Ctl1123d, tooltip_shown, {
    use life::*;
    let mut s = screen();
    let r = s.rect("text:'Tip'");
    s.hover(r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.advance(300);
    println!("tip up {}", up_now(&mut s));
    verify!(up_now(&mut s));
    s.between(|k, cx, c| k.set_show_tip(cx, c, false));
    after_gone(&mut s, "tooltip");
});

rdil_test!(Ctl1123d, palette_open, {
    use life::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_open_palette(cx, c, up));
    verify!(up_now(&mut s));
    s.between(|k, cx, c| k.set_show_palette(cx, c, false));
    after_gone(&mut s, "palette");
});

rdil_test!(Ctl1123d, delay_button_held, {
    use life::*;
    let mut s = screen();
    let r = s.rect("DelayButton");
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    ev(&mut s, InputKind::Press, M, x, y);
    s.advance(150);
    s.between(|k, cx, c| k.set_show_delay(cx, c, false));
    s.advance(600);
    ev(&mut s, InputKind::Release, M, x, y);
    println!("activated {}", s.activated());
    compare!(s.activated(), 0);
    after_gone(&mut s, "delay");
});

rdil_test!(Ctl1123d, spin_held, {
    use life::*;
    let mut s = screen();
    let r = s.rect("SpinBox");
    let (x, y) = (r.x + r.w - 12.0, r.y + r.h * 0.5);
    ev(&mut s, InputKind::Press, M, x, y);
    s.advance(900);
    println!("spin while held {}", s.spin_value());
    s.between(|k, cx, c| k.set_show_spin(cx, c, false));
    s.advance(900);
    ev(&mut s, InputKind::Release, M, x, y);
    after_gone(&mut s, "spin");
});

rdil_test!(Ctl1123d, slider_dragged, {
    use life::*;
    let mut s = screen();
    let r = s.rect("Slider");
    let y = r.y + r.h * 0.5;
    ev(&mut s, InputKind::Press, M, r.x + 20.0, y);
    ev(&mut s, InputKind::Move, M, r.x + 80.0, y);
    s.between(|k, cx, c| k.set_show_slider(cx, c, false));
    s.frames(2);
    ev(&mut s, InputKind::Move, M, r.x + 120.0, y);
    ev(&mut s, InputKind::Release, M, r.x + 120.0, y);
    after_gone(&mut s, "slider");
});

rdil_test!(Ctl1123d, swipe_dragged, {
    use life::*;
    let mut s = screen();
    let r = s.rect("SwipeView");
    let y = r.y + r.h * 0.5;
    ev(&mut s, InputKind::Press, T, r.x + 250.0, y);
    for i in 1..=5 {
        ev(&mut s, InputKind::Move, T, r.x + 250.0 - 25.0 * i as f32, y);
    }
    s.between(|k, cx, c| k.set_show_swipe(cx, c, false));
    s.frames(2);
    ev(&mut s, InputKind::Move, T, r.x + 50.0, y);
    ev(&mut s, InputKind::Release, T, r.x + 50.0, y);
    after_gone(&mut s, "swipe");
});

rdil_test!(Ctl1123d, swipe_settling, {
    use life::*;
    let mut s = screen();
    let r = s.rect("SwipeView");
    let y = r.y + r.h * 0.5;
    ev(&mut s, InputKind::Press, T, r.x + 250.0, y);
    for i in 1..=5 {
        ev(&mut s, InputKind::Move, T, r.x + 250.0 - 30.0 * i as f32, y);
    }
    ev(&mut s, InputKind::Release, T, r.x + 100.0, y);
    s.frames(2); // snapping to the next page
    s.between(|k, cx, c| k.set_show_swipe(cx, c, false));
    after_gone(&mut s, "swipe settling");
});

rdil_test!(Ctl1123d, split_dragged, {
    use life::*;
    let mut s = screen();
    let r = s.rect("SplitView");
    let y = r.y + r.h * 0.5;
    // The handle is just past the first pane's 150.
    let hx = r.x + 151.0;
    ev(&mut s, InputKind::Press, M, hx, y);
    ev(&mut s, InputKind::Move, M, hx + 20.0, y);
    s.between(|k, cx, c| k.set_show_split(cx, c, false));
    s.frames(2);
    ev(&mut s, InputKind::Move, M, hx + 40.0, y);
    ev(&mut s, InputKind::Release, M, hx + 40.0, y);
    after_gone(&mut s, "split");
});

mod shrink {
    use super::*;
    pub type P = Review1123dShrink;
    pub type S = Screen<P>;

    pub fn run(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
        s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
    }

    pub fn screen() -> S {
        let mut s: S = Screen::with(opts());
        s.frames(2);
        s
    }

    pub fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    pub fn tap_after(s: &mut S, what: &str) {
        s.frames(3);
        let before = s.taps();
        s.tap("Button{text='After'}");
        s.frames(3);
        println!("{what}: tap reached the screen {}", s.taps() == before + 1);
        compare!(s.taps(), before + 1);
    }
}

rdil_test!(Ctl1123d, menu_rows_go_while_highlighted, {
    use shrink::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    for _ in 0..5 {
        key(&mut s, Key_Down);
    }
    println!("menu index before {}", s.menu_index());
    s.between(|k, cx, c| k.set_menu_rows(cx, c, strings(&["A"])));
    s.frames(3);
    println!("menu index after {} (open {})", s.menu_index(), s.menu_open());
    compare!(s.menu_index(), -1);
    key(&mut s, Key_Return);
    s.frames(3);
    println!("Return on the gone row: picked '{}', open {}, index {}", s.menu_picked(), s.menu_open(), s.menu_index());
    if !s.menu_open() {
        run(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    }
    key(&mut s, Key_Down);
    println!("Down: index {}", s.menu_index());
    key(&mut s, Key_Return);
    s.frames(3);
    println!("picked '{}'", s.menu_picked());
    compare!(s.menu_picked(), "A");
    tap_after(&mut s, "menu");
});

rdil_test!(Ctl1123d, tabs_go_while_current, {
    use shrink::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_last_tab(cx, c, up));
    println!("bar {} / {}", s.bar_index(), s.bar_count());
    s.between(|k, cx, c| k.set_n_tabs(cx, c, 2));
    s.frames(4);
    println!("bar after {} / {}", s.bar_index(), s.bar_count());
    compare!(s.bar_count(), 2);
    compare!(s.bar_index(), 1);
    for k in [Key_Left, Key_Right, Key_Space] {
        key(&mut s, k);
    }
    s.frames(3);
    println!("bar after keys {}", s.bar_index());
    s.between(|k, cx, c| k.set_n_tabs(cx, c, 0));
    s.frames(3);
    println!("bar emptied {} / {}", s.bar_index(), s.bar_count());
    compare!(s.bar_index(), -1);
    s.between(|k, cx, c| k.set_n_tabs(cx, c, 3));
    s.frames(3);
    println!("bar refilled {} / {}", s.bar_index(), s.bar_count());
    compare!(s.bar_index(), 0);
    tap_after(&mut s, "tabs");
});

rdil_test!(Ctl1123d, pages_go_while_shown, {
    use shrink::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_last_page(cx, c, up));
    s.advance(600);
    println!("swipe {} / {}", s.swipe_index(), s.swipe_count());
    s.between(|k, cx, c| k.set_n_pages(cx, c, 2));
    s.frames(3);
    s.advance(600);
    println!("swipe after {} / {}", s.swipe_index(), s.swipe_count());
    compare!(s.swipe_count(), 2);
    compare!(s.swipe_index(), 1);
    // The page shown is page 1, not a gap.
    #[cfg(feature = "grab")]
    {
        let r = s.rect("SwipeView");
        let b = s.grab();
        let o = (((r.y + r.h * 0.5) as i32 * b.w + (r.x + r.w * 0.5) as i32) * 4) as usize;
        println!("centre pixel {} {} {}", b.rgba[o], b.rgba[o + 1], b.rgba[o + 2]);
        verify!(b.rgba[o] < 60 && b.rgba[o + 2] > 200); // page 1 is blue
    }
    tap_after(&mut s, "pages");
});

rdil_test!(Ctl1123d, pages_go_mid_drag, {
    use shrink::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_last_page(cx, c, up));
    s.advance(600);
    let r = s.rect("SwipeView");
    let y = r.y + r.h * 0.5;
    ev(&mut s, InputKind::Press, T, r.x + 60.0, y);
    for i in 1..=5 {
        ev(&mut s, InputKind::Move, T, r.x + 60.0 + 30.0 * i as f32, y);
    }
    s.between(|k, cx, c| k.set_n_pages(cx, c, 1));
    s.frames(2);
    ev(&mut s, InputKind::Move, T, r.x + 240.0, y);
    ev(&mut s, InputKind::Release, T, r.x + 240.0, y);
    s.advance(800);
    println!("swipe after drag {} / {}", s.swipe_index(), s.swipe_count());
    compare!(s.swipe_index(), 0);
    tap_after(&mut s, "pages drag");
});

fn print_kids(cx: &Cx, it: rdil_ui::ItemId, label: &str) {
    for (n, k) in (0..).map_while(|i| cx.tree.child_at(it, i)).enumerate() {
        let f = cx.tree.frame(k);
        println!("  {label} {n}: x {:.0} w {:.0} vis {}", f.x, f.w, cx.tree.get(k).is_some_and(|n| n.visible));
    }
}

rdil_test!(Ctl1123d, pane_goes_while_dragged, {
    use shrink::*;
    let mut s = screen();
    let sv = s.find("SplitView").item();
    let r = s.rect("SplitView");
    if let Some(sv) = sv {
        print_kids(s.cx(), sv, "child");
    }
    // The second handle: between the 2nd and 3rd panes, about 120 + 120 in.
    let hx = r.x + 245.0;
    let y = r.y + r.h * 0.5;
    ev(&mut s, InputKind::Press, M, hx, y);
    ev(&mut s, InputKind::Move, M, hx + 15.0, y);
    s.between(|k, cx, c| k.set_third_pane(cx, c, false));
    s.frames(2);
    ev(&mut s, InputKind::Move, M, hx + 40.0, y);
    ev(&mut s, InputKind::Move, M, hx - 40.0, y);
    ev(&mut s, InputKind::Release, M, hx - 40.0, y);
    s.frames(3);
    if let Some(sv) = sv {
        print_kids(s.cx(), sv, "after");
    }
    s.between(|k, cx, c| k.set_third_pane(cx, c, true));
    s.frames(3);
    tap_after(&mut s, "split");
});

rdil_test!(Ctl1123d, toolbar_row_goes_while_dragged, {
    use shrink::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_edit_tools(cx, c, up));
    let r = s.rect("EditableToolBarModel");
    let y = r.y + r.h * 0.5;
    let x0 = r.x + 200.0;
    ev(&mut s, InputKind::Press, M, x0, y);
    for i in 1..=6 {
        ev(&mut s, InputKind::Move, M, x0 - 20.0 * i as f32, y);
    }
    let row = |k: &str, t: &str| EditableToolBarItem { key: k.into(), text: t.into(), ..Default::default() };
    let rows = vec![row("a", "Alpha"), row("b", "Beta")];
    s.between(move |k, cx, c| k.set_bar_rows(cx, c, rows));
    s.frames(3);
    for i in 1..=6 {
        ev(&mut s, InputKind::Move, M, x0 - 120.0 + 30.0 * i as f32, y);
    }
    ev(&mut s, InputKind::Release, M, x0 + 60.0, y);
    s.frames(3);
    run(&mut s, |k, cx, c, up| k.fn_save_tools(cx, c, up));
    println!("keys {}, saved {}", s.tool_keys(), s.saved_order().len());
    for k in s.saved_order().clone() {
        println!("  saved {k}");
    }
    verify!(s.tool_keys() == 2);
    tap_after(&mut s, "toolbar");
});

rdil_test!(Ctl1123d, radios_go_while_checked, {
    use shrink::*;
    let mut s = screen();
    s.tap("text:'R3'");
    s.frames(2);
    println!("radio {}", s.radio_picked());
    compare!(s.radio_picked(), 3);
    let mut h = false;
    s.call_with(|k, cx, c| h = k.fn_grp_has(cx, c, &mut NoUp));
    verify!(h);
    s.between(|k, cx, c| k.set_n_radios(cx, c, 2));
    s.frames(3);
    let mut gh = true;
    s.call_with(|k, cx, c| gh = k.fn_grp_has(cx, c, &mut NoUp));
    println!("group after the checked one went: has {gh}, state {}", s.grp_state());
    verify!(!gh);
    compare!(s.grp_state(), 0);
    for k in [Key_Up, Key_Down, Key_Space, Key_Tab] {
        key(&mut s, k);
    }
    s.frames(2);
    s.between(|k, cx, c| k.set_n_radios(cx, c, 4));
    s.frames(3);
    s.tap("text:'R1'");
    s.frames(2);
    compare!(s.radio_picked(), 1);
    tap_after(&mut s, "radios");
});

rdil_test!(Ctl1123d, combo_rows_go_while_highlighted, {
    use shrink::*;
    let mut s = screen();
    s.tap("ComboBox");
    s.frames(3);
    for _ in 0..5 {
        key(&mut s, Key_Down);
    }
    println!("combo hi before {}", s.combo_hi());
    s.between(|k, cx, c| k.set_combo_rows(cx, c, strings(&["One", "Two"])));
    s.frames(3);
    println!("combo hi after {}", s.combo_hi());
    key(&mut s, Key_Return);
    s.frames(3);
    println!("combo {} '{}'", s.combo_index(), s.combo_text());
    verify!(s.combo_index() >= 0 && s.combo_index() < 2);
    tap_after(&mut s, "combo");
});

rdil_test!(Ctl1123d, combo_current_past_new_end, {
    use shrink::*;
    let mut s = screen();
    s.tap("ComboBox");
    s.frames(3);
    for _ in 0..5 {
        key(&mut s, Key_Down);
    }
    key(&mut s, Key_Return);
    s.frames(3);
    println!("combo picked {} '{}'", s.combo_index(), s.combo_text());
    s.between(|k, cx, c| k.set_combo_rows(cx, c, strings(&["One", "Two"])));
    s.frames(3);
    println!("combo after shrink {} '{}'", s.combo_index(), s.combo_text());
    verify!(s.combo_index() < 2);
});

/// The Texts under `it` that say exactly `words` (an open list's rows are in its popup's
/// tree, which a selector does not walk).
fn texts_saying(cx: &Cx, it: Option<rdil_ui::ItemId>, words: &str, out: &mut Vec<rdil_ui::ItemId>) {
    let Some(it) = it else { return };
    if !cx.tree.get(it).is_some_and(|n| n.visible) {
        return;
    }
    if cx.tree.text(it).is_some_and(|t| t.text.len() == words.len() && t.text.starts_with(words)) {
        out.push(it);
    }
    let mut i = 0;
    while let Some(k) = cx.tree.child_at(it, i) {
        texts_saying(cx, Some(k), words, out);
        i += 1;
    }
}

fn rows_saying<C: Component>(s: &mut Screen<C>, list: Option<rdil_ui::ItemId>, words: &str) -> usize {
    let mut found = Vec::new();
    texts_saying(s.cx(), list, words, &mut found);
    found.len()
}

fn tap_row<C: Component>(s: &mut Screen<C>, list: Option<rdil_ui::ItemId>, words: &str) -> bool {
    let mut found = Vec::new();
    texts_saying(s.cx(), list, words, &mut found);
    let Some(&it) = found.first() else { return false };
    let r = s.cx().tree.frame(it);
    s.tap_at(r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.frames(3);
    true
}

// A long list makes a window of its rows, not all of them, and the window goes with the
// scroll: the last row is there to be tapped once the highlight has gone to it (controls
// review 2026-12-24).
rdil_test!(Ctl1123d, combo_long_list_makes_the_rows_in_sight, {
    use shrink::*;
    let mut s = screen();
    let rows: Vec<String> = (0..500).map(|i| format!("Row {i}")).collect();
    s.between(|k, cx, c| k.set_combo_rows(cx, c, rows));
    s.frames(3);
    s.call_with(|k, cx, c| k.fn_open_combo(cx, c, &mut NoUp));
    s.frames(3);
    s.advance(400);
    let combo = s.find("#combo").item();
    let list = combo.and_then(|d| rdil_ui::popup::popup_of(s.cx(), d).content);
    verify!(list.is_some());
    // Far fewer rows than values: the first are there, one far down is not.
    compare!(rows_saying(&mut s, list, "Row 1"), 1);
    compare!(rows_saying(&mut s, list, "Row 300"), 0);
    // To the last row, as End takes the highlight there.
    s.call_with(|k, cx, c| k.fn_combo_to(cx, c, &mut NoUp, 499));
    s.frames(3);
    s.advance(400);
    compare!(rows_saying(&mut s, list, "Row 1"), 0);
    verify!(tap_row(&mut s, list, "Row 499"));
    compare!(s.combo_index(), 499);
    compare!(s.combo_text(), "Row 499");
    // Back near the top, a row there.
    s.call_with(|k, cx, c| k.fn_open_combo(cx, c, &mut NoUp));
    s.frames(3);
    s.advance(400);
    s.call_with(|k, cx, c| k.fn_combo_to(cx, c, &mut NoUp, 3));
    s.frames(3);
    s.advance(400);
    // (row 3 is at the list's top now; the one under it is in sight)
    verify!(tap_row(&mut s, list, "Row 4"));
    compare!(s.combo_index(), 4);
});

// The same with a `delegate:` of the screen's own: its elements run over the window too,
// each showing the row it stands for, and a tap picks that row.
rdil_test!(Ctl1123d, combo_long_list_with_a_delegate, {
    use shrink::*;
    let mut s = screen();
    let rows: Vec<String> = (0..400).map(|i| format!("Item {i}")).collect();
    s.between(|k, cx, c| k.set_long_rows(cx, c, rows));
    s.frames(3);
    s.call_with(|k, cx, c| k.fn_open_long(cx, c, &mut NoUp));
    s.frames(3);
    s.advance(400);
    let combo = s.find("#longCombo").item();
    let list = combo.and_then(|d| rdil_ui::popup::popup_of(s.cx(), d).content);
    verify!(list.is_some());
    compare!(s.long_made(), 100);
    compare!(rows_saying(&mut s, list, "d Item 1"), 1);
    compare!(rows_saying(&mut s, list, "d Item 300"), 0);
    s.call_with(|k, cx, c| k.fn_long_to(cx, c, &mut NoUp, 399));
    s.frames(3);
    s.advance(400);
    compare!(rows_saying(&mut s, list, "d Item 1"), 0);
    verify!(tap_row(&mut s, list, "d Item 399"));
    compare!(s.long_index(), 399);
    compare!(s.long_text(), "Item 399");
    // A short list after a long one: every row, from the first.
    s.between(|k, cx, c| k.set_long_rows(cx, c, strings(&["a", "b", "c"])));
    s.frames(3);
    s.call_with(|k, cx, c| k.fn_open_long(cx, c, &mut NoUp));
    s.frames(3);
    s.advance(400);
    compare!(s.long_made(), 3);
    verify!(tap_row(&mut s, list, "d b"));
    compare!(s.long_index(), 1);
});

rdil_test!(Ctl1123d, tumbler_values_shrink, {
    use shrink::*;
    let mut s = screen();
    run(&mut s, |k, cx, c, up| k.fn_tumbler_last(cx, c, up));
    s.advance(600);
    println!("tumbler {} '{}'", s.tumbler_index(), s.tumbler_text());
    s.between(|k, cx, c| k.set_tumbler_rows(cx, c, strings(&["0", "1", "2"])));
    s.frames(3);
    s.advance(600);
    println!("tumbler after {} '{}'", s.tumbler_index(), s.tumbler_text());
    compare!(s.tumbler_index(), 2);
    compare!(s.tumbler_text(), "2");
    // Grown again past the rows shown: it wraps again, still on "2".
    s.between(|k, cx, c| k.set_tumbler_rows(cx, c, strings(&["0", "1", "2", "3", "4", "5", "6"])));
    s.frames(3);
    s.advance(600);
    println!("tumbler regrown {} '{}'", s.tumbler_index(), s.tumbler_text());
    compare!(s.tumbler_index(), 2);
});

mod change {
    use super::*;
    pub type P = Review1123dChange;
    pub type S = Screen<P>;

    pub fn screen() -> S {
        let mut s: S = Screen::with(opts());
        s.frames(2);
        s
    }
}

// `to` lowered under the held up button: the value comes down to it and the repeat goes no
// further.
rdil_test!(Ctl1123d, spin_to_lowered_while_held, {
    use change::*;
    let mut s = screen();
    let r = s.rect("SpinBox");
    let (x, y) = (r.x + r.w - 12.0, r.y + r.h * 0.5);
    ev(&mut s, InputKind::Press, M, x, y);
    s.advance(700);
    println!("held: {}", s.spin_now());
    s.between(|k, cx, c| k.set_spin_to(cx, c, 97));
    s.advance(700);
    println!("to 97: {}", s.spin_now());
    compare!(s.spin_now(), 97);
    ev(&mut s, InputKind::Release, M, x, y);
    s.frames(2);
    s.between(|k, cx, c| k.set_spin_to(cx, c, 50));
    s.frames(3);
    println!("to 50 at rest: {}", s.spin_now());
    compare!(s.spin_now(), 50);
});

// The range shrunk under a drag: the value stays inside it.
rdil_test!(Ctl1123d, slider_to_lowered_mid_drag, {
    use change::*;
    let mut s = screen();
    let r = s.rect("Slider");
    let y = r.y + r.h * 0.5;
    ev(&mut s, InputKind::Press, M, r.x + r.w * 0.5, y);
    ev(&mut s, InputKind::Move, M, r.x + r.w * 0.7, y);
    println!("dragged: {:.2}", s.slider_value());
    s.between(|k, cx, c| k.set_slider_to(cx, c, 40.0));
    s.frames(2);
    println!("to 40 mid-drag: value {:.2} position {:.3}", s.slider_value(), s.slider_pos());
    verify!(s.slider_value() <= 40.0);
    ev(&mut s, InputKind::Move, M, r.x + r.w * 0.9, y);
    println!("moved on: value {:.2}", s.slider_value());
    verify!(s.slider_value() <= 40.0);
    ev(&mut s, InputKind::Release, M, r.x + r.w * 0.9, y);
    s.frames(2);
    verify!(s.slider_pos() <= 1.0001);
});

rdil_test!(Ctl1123d, range_to_lowered, {
    use change::*;
    let mut s = screen();
    s.between(|k, cx, c| k.set_range_to(cx, c, 50.0));
    s.frames(3);
    println!("range 0..50: first {:.2} second {:.2}", s.range_first(), s.range_second());
    verify!(s.range_second() <= 50.0);
    verify!(s.range_first() <= s.range_second());
    s.between(|k, cx, c| k.set_range_to(cx, c, 10.0));
    s.frames(3);
    println!("range 0..10: first {:.2} second {:.2}", s.range_first(), s.range_second());
    verify!(s.range_second() <= 10.0);
    verify!(s.range_first() <= s.range_second());
});

// The button the keyboard is on goes: Return still does what the dialog's default does (or
// nothing), and nothing is left focused that is gone.
rdil_test!(Ctl1123d, dialog_focused_button_goes, {
    use change::*;
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_open_dialog(cx, c, &mut NoUp));
    key(&mut s, Key_Right); // from the default button to the other one
    key(&mut s, Key_Right);
    s.frames(2);
    s.between(|k, cx, c| k.set_dlg_buttons(cx, c, 0x400)); // Ok only
    s.frames(3);
    key(&mut s, Key_Tab);
    key(&mut s, Key_Return);
    s.frames(3);
    println!("accepted {} rejected {} open {}", s.dlg_accepted(), s.dlg_rejected(), s.dlg_open());
    compare!(s.dlg_accepted(), 1);
});

// Fewer pages while a dot is pressed: the release commits no page past the end.
rdil_test!(Ctl1123d, pager_shrinks_while_pressed, {
    use change::*;
    let mut s = screen();
    let r = s.rect("PageIndicator");
    let (x, y) = (r.x + r.w - 8.0, r.y + r.h * 0.5); // the last dot
    ev(&mut s, InputKind::Press, T, x, y);
    println!("pressed {}", s.pager_pressed());
    s.between(|k, cx, c| k.set_page_count(cx, c, 3));
    s.frames(2);
    println!("pressed after shrink {}", s.pager_pressed());
    ev(&mut s, InputKind::Release, T, x, y);
    s.frames(2);
    println!("current {} of 3", s.page_current());
    verify!(s.page_current() < 3);
});

rdil_test!(Ctl1123d, dial_to_lowered, {
    use change::*;
    let mut s = screen();
    s.between(|k, cx, c| k.set_dial_to(cx, c, 50));
    s.frames(3);
    println!("dial: {:.2}", s.dial_value());
    verify!(s.dial_value() <= 50.0);
});

rdil_test!(Ctl1123d, tumbler_rows_change, {
    use change::*;
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_tumbler_to(cx, c, &mut NoUp, 5));
    s.advance(500);
    s.between(|k, cx, c| k.set_tumbler_rows(cx, c, 3));
    s.frames(3);
    s.advance(500);
    println!("tumbler {}", s.tumbler_index());
    compare!(s.tumbler_index(), 5);
    s.between(|k, cx, c| k.set_tumbler_rows(cx, c, 9)); // more than the values: a list, not a ring
    s.frames(3);
    s.advance(500);
    println!("tumbler, 9 rows of 7: {}", s.tumbler_index());
    compare!(s.tumbler_index(), 5);
});

rdil_test_main!();
