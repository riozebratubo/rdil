//! Compatibility review (2026-10-10): behaviours a ported screen relies on, probed at run
//! time -- DIL's tests/regress/compat-1010/compat_1010_dtest.cpp against
//! screens/compat-1010-probe.dil. Each check states what is expected. Eight checks
//! (written sizes clamped, Drawer width, ToolTip defaults, Popup placement, overflowing
//! tabs) are DIL's open findings: the compatibility plan (D1, D4, D9, Q1.4, A9) was
//! decided and never carried out, and DIL fails them alike. They are XFAIL here: an XPASS
//! says the plan has landed. (D9 keeps the ToolTip defaults on purpose: those two checks
//! are to be rewritten, per its Q0.)

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_fail, rdil_test, rdil_test_main};
use rdil_test_controls::style::compat_1010_probe::CompatProbe1010;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = CompatProbe1010;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 700.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

// `width: 30; height: 20` is the size, whatever the implicit size.
rdil_test!(Compat1010, written_size_is_not_clamped, {
    let mut s = screen();
    let (b, c, w) = (s.rect("#bsm"), s.rect("#csm"), s.rect("#ssm"));
    expect_fail!("", "DIL's the compatibility plan is not done; rdil as DIL");
    expect2!((b.w - 30.0).abs() <= 0.5 && (b.h - 20.0).abs() <= 0.5, format!("Button {{ width: 30; height: 20 }} is {b:?} (expected: 30x20)"));
    expect_fail!("", "DIL's the compatibility plan is not done; rdil as DIL");
    expect2!((c.h - 20.0).abs() <= 0.5, format!("CheckBox {{ height: 20 }} is {c:?} (expected: 20 tall)"));
    expect_fail!("", "DIL's the compatibility plan is not done; rdil as DIL");
    expect2!((w.h - 20.0).abs() <= 0.5, format!("Switch {{ height: 20 }} is {w:?} (expected: 20 tall)"));
});

// Control.mirrored is the item's effective LayoutMirroring.
rdil_test!(Compat1010, layout_mirroring_mirrors_controls, {
    let s = screen();
    expect2!(s.cbm_mirrored(), "a CheckBox under LayoutMirroring.enabled + childrenInherit is mirrored (expected: true)");
});

// a lone RadioButton (autoExclusive: false, no group) toggles off.
rdil_test!(Compat1010, non_exclusive_radio_unchecks, {
    let mut s = screen();
    expect2!(s.rnx_checked(), "it starts checked");
    let r = s.rect("#rnx");
    s.tap_at(r.x + 12.0, r.y + r.h * 0.5);
    s.frames(5);
    expect2!(!s.rnx_checked(), "a click on a checked RadioButton with autoExclusive: false unchecks it");
});

// Drawer.width is the drawer's own width.
rdil_test!(Compat1010, drawer_width_is_the_panel, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_drawer(cx, c, up));
    s.advance(600);
    s.frames(5);
    let r = s.rect("#dwr");
    let dw = T::drawer_width(s.cx());
    expect_fail!("", "DIL's the compatibility plan is not done; rdil as DIL");
    expect2!(r.w <= 123.5 && r.w > 60.0, format!("a Drawer written width: 123 holds content {r:?} (Theme.drawerWidth {dw}); expected: the drawer is 123 wide"));
    call(&mut s, |k, cx, c, up| k.fn_close_drawer(cx, c, up));
    s.advance(600);
});

// Menu.width is the menu's width.
rdil_test!(Compat1010, menu_width_is_the_menu, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    s.frames(5);
    let r = s.rect("#mwi");
    let mw = T::menu_width(s.cx());
    expect2!(r.w >= 300.0, format!("a MenuItem in a Menu written width: 380 is {r:?} (Theme.menuWidth {mw}); expected: about 380 less the paddings"));
    call(&mut s, |k, cx, c, up| k.fn_close_menu(cx, c, up));
});

// qquicktooltip.cpp: delay = 0, timeout = -1.
rdil_test!(Compat1010, tool_tip_defaults, {
    let s = screen();
    expect_fail!("", "DIL's the compatibility plan is not done; rdil as DIL");
    expect2!(s.tip_delay().abs() <= 0.01, format!("ToolTip.delay defaults to {} (expected: 0)", s.tip_delay()));
    expect_fail!("", "DIL's the compatibility plan is not done; rdil as DIL");
    expect2!(s.tip_timeout() < 0.0, format!("ToolTip.timeout defaults to {} (expected: -1, stays up)", s.tip_timeout()));
});

// a Popup with no x/y sits at its parent's (0, 0).
rdil_test!(Compat1010, popup_without_position_opens_at_parent_origin, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_popup(cx, c, up));
    s.frames(5);
    let r = s.rect("#pdr");
    expect_fail!("", "DIL's the compatibility plan is not done; rdil as DIL");
    expect2!((r.x - 200.0).abs() <= 2.0 && (r.y - 300.0).abs() <= 2.0, format!("a Popup with no x/y under an item at 200,300 shows its content at {r:?} (expected: 200,300)"));
    call(&mut s, |k, cx, c, up| k.fn_close_popup(cx, c, up));
});

// each RangeSlider handle is a Tab stop; the keys move the focused one.
rdil_test!(Compat1010, range_slider_second_handle_by_keyboard, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_range(cx, c, up));
    s.frames(3);
    expect2!(s.rs_focused(), "the range slider has focus");
    s.key(Key_Right, 0, "");
    s.frames(3);
    expect2!((s.rs_first() - 3.0).abs() <= 0.01, format!("Right moves the first handle: {}", s.rs_first()));
    s.key(Key_Tab, 0, "");
    s.frames(3);
    s.key(Key_Left, 0, "");
    s.frames(3);
    expect2!((s.rs_second() - 7.0).abs() <= 0.01, format!("Tab then Left moves the second handle: second = {}, focus on the next button: {} (expected: 7)", s.rs_second(), s.after_focused()));
});

// TabBar keeps tabs at their implicit width and flicks when they overflow.
rdil_test!(Compat1010, overflowing_tabs_keep_their_width, {
    let mut s = screen();
    let t = s.rect("#to1");
    // (an expected failure until the controls review of 2026-12-25 made a bar that
    // scrolls give each tab its own label's width)
    expect2!(t.w >= 70.0, format!("the first of six long tabs in a 300 bar is {t:?} wide (expected: its implicit width, the bar flickable)"));
});

rdil_test_main!();
