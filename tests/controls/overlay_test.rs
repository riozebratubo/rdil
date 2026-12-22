//! v10 stage 4: what is drawn over the screen -- Popup, Drawer, Menu, Dialog, ToolTip (DIL's
//! tests/controls-core/overlay_dtest.cpp), against screens/overlay-test.dil, at scale 1 and
//! 16 ms frames. DIL's driver kept raw frames because Screen<T> could not call a nested
//! element's function; rdil's support::control() can.

#[path = "support.rs"]
mod support;

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::drawer::Drawer;
use rdil_test_controls::style::menu::Menu;
use rdil_test_controls::style::overlay_test::OverlayTest;
use rdil_test_controls::style::theme::Theme;
use rdil_test_controls::style::tool_tip::ToolTip;
use rdil_ui::generated::NoUp;

use rdil_ui::{ItemId, Rect};
use support::{control, flag, kid};

type S = Screen<OverlayTest>;
const REGION: Rect = Rect { x: 0.0, y: 0.0, w: 400.0, h: 800.0 };

fn screen() -> S {
    rdil_test_controls::install_font();
    let mut s: S = Screen::with(ScreenOptions { width: REGION.w, height: REGION.h, scale: 1.0, dt: 0.016, start: 0.0 });
    s.frames(3);
    s
}

/// DIL's at(): down or up, then two frames.
fn at(s: &mut S, x: f32, y: f32, down: bool) {
    if down {
        s.press(1, x, y);
    } else {
        s.release(1, x, y);
    }
    s.frames(1);
}
fn tap_at(s: &mut S, x: f32, y: f32) {
    at(s, x, y, true);
    at(s, x, y, false);
}
fn tap_rect(s: &mut S, r: Rect, fx: f32, fy: f32) {
    tap_at(s, r.x + r.w * fx, r.y + r.h * fy);
}
fn tap(s: &mut S, sel: &str) {
    let r = s.rect(sel);
    tap_rect(s, r, 0.5, 0.5);
}

/// A drag from one point to another, in the screen's own pixels.
fn drag_at(s: &mut S, x0: f32, y0: f32, x1: f32, y1: f32, steps: usize) {
    s.press(1, x0, y0);
    s.frames(1);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        s.pointer_move(1, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
    }
    s.release(1, x1, y1);
    s.frames(2);
}

fn popup_frame(s: &mut S, sel: &str) -> Rect {
    let it = s.find(sel).item();
    it.map_or(Rect::default(), |i| rdil_ui::popup::popup_of(s.cx(), i).frame())
}

fn opened(s: &mut S, sel: &str) -> bool {
    flag(s, sel, "opened")
}

fn num(s: &mut S, sel: &str, name: &str) -> f64 {
    s.prop(sel, name).parse().unwrap_or(f64::NAN)
}

rdil_test!(Overlay, popup, {
    let mut s = screen();
    expect2!(!opened(&mut s, "#sheet"), "a Popup starts closed");
    // Nothing of it is drawn, and it takes no room in the column it is written in.
    let (opener, tail) = (s.rect("#opener"), s.rect("#tail"));
    expect2!(tail.y < opener.y + opener.h + 20.0, "and takes no room in the layout it is written in");
    tap(&mut s, "#opener");
    expect2!(opened(&mut s, "#sheet"), "the button opens it");
    expect2!(s.opens() == 1, "and onOpenedChanged ran");
    // It is drawn over the screen, in the middle of it, at the width it asked for.
    let r = popup_frame(&mut s, "#sheet");
    expect2!(r.w > 190.0 && r.w < 210.0, format!("it is as wide as it asked to be ({})", r.w));
    expect2!(r.h > 0.0, "and as tall as what is in it");
    expect2!(r.x > REGION.x + 40.0 && r.x + r.w < REGION.x + REGION.w - 40.0, "centred across the screen");
    expect2!(r.y > REGION.y + 100.0, "and down the middle of it");
    // A press on a button under a modal popup closes the popup and reaches nothing else.
    tap(&mut s, "#tail");
    expect2!(!opened(&mut s, "#sheet"), "a press outside closes it");
    expect2!(s.closes() == 1, format!("which is a change of its own ({})", s.closes()));
    expect2!(s.closes() < 100, "and what was under it did not hear the press");
    // A press inside it is the popup's.
    tap(&mut s, "#opener");
    expect2!(opened(&mut s, "#sheet"), "it opens again");
    tap(&mut s, "#sheetClose");
    expect2!(!opened(&mut s, "#sheet"), "a button inside it closes it");
    expect2!(s.closes() == 2, "and that is a change too");
    expect2!(s.opens() == 2, "with as many opens as closes");
});

rdil_test!(Overlay, drawer, {
    let mut s = screen();
    expect2!(num(&mut s, "#menu", "position") < 0.01, "a Drawer starts shut");
    expect2!(!opened(&mut s, "#menu"), "and says so");
    // A drag from the left edge brings it in, and letting go past halfway finishes it.
    drag_at(&mut s, REGION.x + 4.0, REGION.y + 300.0, REGION.x + 120.0, REGION.y + 300.0, 6);
    s.frames(30);
    expect2!(opened(&mut s, "#menu"), "a drag from the edge opens it");
    // What is in it is tappable where the panel now is.
    tap_at(&mut s, REGION.x + 60.0, REGION.y + 30.0);
    expect2!(s.picks() == 1, format!("a row inside it clicks ({})", s.picks()));
    s.frames(30);
    expect2!(num(&mut s, "#menu", "position") < 0.01, "and closing it puts it away");
    // open() and a press on the dimmed part.
    control(&mut s, "#menu", |k: &mut Drawer, cx, c| k.fn_open(cx, c, &mut NoUp));
    s.frames(30);
    expect2!(opened(&mut s, "#menu"), "open() brings it in");
    tap_at(&mut s, REGION.x + REGION.w - 20.0, REGION.y + 400.0);
    s.frames(30);
    expect2!(num(&mut s, "#menu", "position") < 0.01, "a press on what it dims closes it");
    expect2!(s.closes() == 0, "and nothing under it heard that press");
    // A short drag springs back.
    drag_at(&mut s, REGION.x + 4.0, REGION.y + 300.0, REGION.x + 30.0, REGION.y + 300.0, 6);
    s.frames(30);
    expect2!(num(&mut s, "#menu", "position") < 0.01, "a short drag springs back");
});

rdil_test!(Overlay, menu, {
    let mut s = screen();
    expect2!(!opened(&mut s, "#moreMenu"), "a Menu starts closed");
    tap(&mut s, "#more");
    expect2!(opened(&mut s, "#moreMenu"), "the button it is written in opens it");
    // Under that button, and as wide as it asked to be.
    let r = popup_frame(&mut s, "#moreMenu");
    let b = s.rect("#more");
    expect2!(r.y >= b.y + b.h - 1.0, "and puts it under it");
    expect2!(r.w > 170.0 && r.w < 190.0, format!("at the width it asked for ({})", r.w));
    // Picking a row does what it says and closes the menu.
    tap_at(&mut s, r.x + r.w * 0.5, r.y + 4.0 + 8.0);
    expect2!(s.picks() == 1, "picking a row triggers it");
    expect2!(!opened(&mut s, "#moreMenu"), "and closes the menu");
    // A checkable row keeps its mark.
    control(&mut s, "#moreMenu", |k: &mut Menu, cx, c| k.fn_open(cx, c, &mut NoUp));
    let r2 = popup_frame(&mut s, "#moreMenu");
    tap_at(&mut s, r2.x + r2.w * 0.5, r2.y + r2.h - 32.0); // the last row, inside the padding
    expect2!(s.wrapped(), "a checkable row checks");
    expect2!(!opened(&mut s, "#moreMenu"), "and closes the menu too");
    // A press anywhere else closes it without picking.
    control(&mut s, "#moreMenu", |k: &mut Menu, cx, c| k.fn_open(cx, c, &mut NoUp));
    expect2!(opened(&mut s, "#moreMenu"), "it opens again");
    tap_at(&mut s, REGION.x + REGION.w * 0.5, REGION.y + REGION.h - 4.0);
    expect2!(!opened(&mut s, "#moreMenu"), "a press elsewhere closes it");
    expect2!(s.picks() == 1, "and picks nothing");
});

rdil_test!(Overlay, menu_margin, {
    let mut s = screen();
    // Under its button at the right edge, it keeps Theme.menuMargin off the screen's edge.
    tap(&mut s, "#edge");
    expect2!(opened(&mut s, "#edgeMenu"), "the button at the edge opens its menu");
    let r = popup_frame(&mut s, "#edgeMenu");
    let b = s.rect("#edge");
    let margin = Theme::menu_margin(s.cx()) as f32;
    expect2!(b.x + 180.0 > REGION.w, "the menu is wider than the room right of its button");
    expect2!(r.y >= b.y + b.h - 1.0, "it is still under its button");
    expect2!((r.x + r.w - (REGION.w - margin)).abs() < 1.0, format!("its right edge is Theme.menuMargin ({margin}) off the screen's, at {}", r.x + r.w));
});

rdil_test!(Overlay, popup_like_menu, {
    let mut s = screen();
    // A Popup has the Menu's corners and about a Menu's room inside; only a Dialog is
    // rounder and roomier.
    let (popup_r, menu_r) = (num(&mut s, "#sheet", "cornerRadius"), num(&mut s, "#moreMenu", "cornerRadius"));
    expect2!(popup_r == menu_r, format!("a Popup's corners are a Menu's ({popup_r} vs {menu_r})"));
    let pad = num(&mut s, "#sheet", "padding");
    expect2!(pad <= 16.0, format!("a Popup pads as little as a Menu's rows, not as a Dialog ({pad})"));
    expect2!(num(&mut s, "#ask", "cornerRadius") >= popup_r, "a Dialog is at least as round as a Popup");
});

rdil_test!(Overlay, dialog, {
    // Android's button order, affirmative last: the Dialog follows the platform, as it is
    // made.
    rdil_test_controls::install_font();
    let mut s: S = Screen::with_setup(ScreenOptions { width: REGION.w, height: REGION.h, scale: 1.0, dt: 0.016, start: 0.0 }, |cx| {
        rdil_ui::screen::platform::set_os_override(cx, Some("android"));
    });
    s.frames(3);
    expect2!(!opened(&mut s, "#ask"), "a Dialog starts closed");
    tap(&mut s, "#asker");
    expect2!(opened(&mut s, "#ask"), "the button opens it");
    // Its title is over what it holds and its buttons are under it, inside one rectangle
    // in the middle of the screen.
    let r = popup_frame(&mut s, "#ask");
    expect2!(r.h > 100.0, format!("with room for the title, the text and the buttons (h {})", r.h));
    expect2!(r.y > REGION.y + 100.0, "in the middle of the screen");
    // Its buttons: the footer is the last of the three rows in the box, and holds the
    // spacer, the rejecting button and the accepting one.
    let ask = s.find("#ask").item();
    let cx = s.cx();
    let bx = kid(cx, ask, 1);
    let n = bx.map_or(0, |b| (0..).take_while(|&i| cx.tree.child_at(b, i).is_some()).count());
    let footer: Option<ItemId> = if n > 0 { kid(cx, bx, n - 1) } else { None };
    let (reject, accept) = (kid(cx, footer, 1), kid(cx, footer, 2));
    expect2!(accept.is_some() && reject.is_some(), "with a button at each end of its footer");
    let (rf, af) = (reject.map_or(Rect::default(), |i| cx.tree.frame(i)), accept.map_or(Rect::default(), |i| cx.tree.frame(i)));
    let ff = footer.map_or(Rect::default(), |i| cx.tree.frame(i));
    expect2!(af.x > rf.x, "the accepting one at the right-hand end");
    tap_rect(&mut s, af, 0.5, 0.5);
    expect2!(s.removed() == 1, "the last button accepts");
    expect2!(!opened(&mut s, "#ask"), "and closes it");
    tap(&mut s, "#asker");
    expect2!(opened(&mut s, "#ask"), "it opens again");
    // A press inside it that lands on nothing leaves it up: only a press outside closes it.
    tap_rect(&mut s, ff, 0.1, 0.5);
    expect2!(opened(&mut s, "#ask"), "a press on its own padding leaves it up");
    tap_rect(&mut s, rf, 0.5, 0.5);
    expect2!(s.kept() == 1, "the one beside it rejects");
    expect2!(!opened(&mut s, "#ask"), "and closes it as well");
    rdil_ui::screen::platform::set_os_override(s.cx(), None);
});

rdil_test!(Overlay, tooltip, {
    let mut s = screen();
    expect2!(!opened(&mut s, "#tip"), "a ToolTip is not up to begin with");
    // show()'s .dil defaults, spelled out: the sentinel ("\x01": keep the words) and -1
    // (the tip's own timeout).
    control(&mut s, "#tip", |k: &mut ToolTip, cx, c| k.fn_show(cx, c, &mut NoUp, "\u{1}".into(), -1.0));
    expect2!(opened(&mut s, "#tip"), "show() puts it up");
    // Beside the button it is written in, as wide as what it says.
    let r = popup_frame(&mut s, "#tip");
    let b = s.rect("#more");
    expect2!(r.h > 0.0 && r.w > 0.0, "with a rectangle of its own");
    expect2!(r.y + r.h <= b.y + 1.0, "above the control it is about, as the tips are");
    control(&mut s, "#tip", |k: &mut ToolTip, cx, c| k.fn_hide(cx, c, &mut NoUp));
    expect2!(!opened(&mut s, "#tip"), "hide() takes it away");
    // It goes by itself once its timeout has run.
    control(&mut s, "#tip", |k: &mut ToolTip, cx, c| k.set_timeout(cx, c, 100.0));
    control(&mut s, "#tip", |k: &mut ToolTip, cx, c| k.fn_show(cx, c, &mut NoUp, "\u{1}".into(), -1.0));
    // (control() ran six frames, 96 ms, inside the 100 ms; DIL's call ran two)
    expect2!(opened(&mut s, "#tip"), "it is up again");
    s.frames(12);
    expect2!(!opened(&mut s, "#tip"), "and goes by itself after its timeout");
});

rdil_test_main!();
