//! The members the controls share mean the same on every one of them (DIL's
//! tests/controls-core/common_1115_probe_dtest.cpp), against
//! screens/common-1115-probe.dil: the controls review of 2026-11-15, item 2 -- ControlBase's
//! padding family and spacing, ButtonBase's icon and font groups, declared once.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::common_1115_probe::Ctl1115Common;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::text::Capitalization;
use rdil_ui::{Cx, ItemId};

type C = Ctl1115Common;
const CONTROLS: i32 = 28;

fn screen() -> Screen<C> {
    rdil_test_controls::install_font();
    Screen::with(ScreenOptions { width: 400.0, height: 1400.0, scale: 1.0, ..Default::default() })
}

/// The Text that says `what` under `it`.
fn text_under(cx: &Cx, it: Option<ItemId>, what: &str) -> Option<ItemId> {
    let it = it?;
    if cx.tree.text(it).is_some_and(|t| t.text == what) {
        return Some(it);
    }
    (0..).map_while(|i| cx.tree.child_at(it, i)).find_map(|k| text_under(cx, Some(k), what))
}

fn name(s: &mut Screen<C>, k: i32) -> String {
    let mut out = String::new();
    s.call_with(|x, cx, c| out = x.fn_name(cx, c, k));
    out
}

fn pads(s: &mut Screen<C>, k: i32, given: bool) -> String {
    let mut out = String::new();
    s.call_with(|x, cx, c| out = x.fn_pads(cx, c, k, given));
    out
}

fn wheels(s: &mut Screen<C>) -> String {
    let mut out = String::new();
    s.call_with(|x, cx, c| out = x.fn_wheels(cx, c));
    out
}

fn four(l: f64, r: f64, t: f64, b: f64) -> String {
    format!("{l} {r} {t} {b}")
}

// `padding: 3` is 3 on every side of every control: each side follows its pair and each
// pair `padding`.
rdil_test!(Ctl1115Common, padding_written_is_every_side_on_every_control, {
    let mut s = screen();
    s.frames(3);
    for k in 0..CONTROLS {
        let n = name(&mut s, k);
        expect_compare!(format!("{n}: {}", pads(&mut s, k, true)), format!("{n}: 3 3 3 3"));
    }
});

// Left alone, a control keeps the room its style gives it, which is often not one number.
rdil_test!(Ctl1115Common, padding_left_alone_is_the_styles, {
    let mut s = screen();
    s.frames(3);
    let cx = s.cx();
    let (dp, dvp, fp, tbp) = (T::delegate_padding(cx), T::delegate_vertical_padding(cx), T::frame_padding(cx), T::tool_bar_padding(cx));
    let (tfx, tfy, dlg, dlgt) = (T::text_field_padding_x(cx), T::text_field_padding_y(cx), T::dialog_padding(cx), T::dialog_top_padding(cx));
    let (msp, mp) = (T::menu_side_padding(cx), T::menu_padding(cx));
    // ItemDelegate (7): the style's 16 at the ends, 8 above and below.
    expect_compare!(pads(&mut s, 7, false), four(dp, dp, dvp, dvp));
    // Pane (12): one number.
    expect_compare!(pads(&mut s, 12, false), four(fp, fp, fp, fp));
    // ToolBar (16): at its ends only.
    expect_compare!(pads(&mut s, 16, false), four(tbp, tbp, 0.0, 0.0));
    // TextField (19): more at the ends than above and below.
    expect_compare!(pads(&mut s, 19, false), four(tfx, tfx, tfy, tfy));
    // Dialog (24): its own top.
    expect_compare!(pads(&mut s, 24, false), four(dlg, dlg, dlgt, dlg));
    // Menu (25): its own sides.
    expect_compare!(pads(&mut s, 25, false), four(msp, msp, mp, mp));
    // `padding` itself still reads what it did where screens read it.
    expect_compare!(s.prop("#dg0", "padding"), format!("{dlg}"));
    expect_compare!(s.prop("#idl0", "padding"), format!("{dp}"));
});

// The written padding is where the content really goes, not only what the property says:
// a Label's box grows by it, and a Button's label keeps clear.
rdil_test!(Ctl1115Common, padding_moves_what_is_drawn, {
    let mut s = screen();
    s.frames(3);
    let (plain, padded) = (s.rect("#lb0"), s.rect("#lb3"));
    expect_compare!(padded.w - plain.w, 6.0);
    expect_compare!(padded.h - plain.h, 6.0);
    expect!(s.rect("#idl3").h < s.rect("#idl0").h + 0.5);
    let cd3 = s.find("#cd3").item();
    let at = s.rect("#cd3").x;
    let cx = s.cx();
    let t = text_under(cx, cd3, "c");
    expect!(t.is_some());
    if let Some(t) = t {
        expect!(cx.tree.frame(t).x - at < 3.5 + 0.01); // 16 as the style leaves it
    }
});

// font group reaches the label on the buttons too.
rdil_test!(Ctl1115Common, the_font_group_reaches_a_buttons_label, {
    let mut s = screen();
    s.frames(3);
    let (fancy, fancy_box, fancy_row) = (s.find("#fancy").item(), s.find("#fancyBox").item(), s.find("#fancyRow").item());
    let cx = s.cx();
    let a = text_under(cx, fancy, "fancy").and_then(|t| cx.tree.text(t));
    expect!(a.is_some());
    if let Some(a) = a {
        expect!(a.font_underline);
        expect!(a.font_strikeout);
        expect!(a.capitalization == Capitalization::AllUppercase);
        expect_compare!(a.letter_spacing, 2.0);
    }
    let b = text_under(cx, fancy_box, "fancy").and_then(|t| cx.tree.text(t));
    expect!(b.is_some());
    if let Some(b) = b {
        expect!(b.font_underline);
        expect!(b.capitalization == Capitalization::AllUppercase);
    }
    let c = text_under(cx, fancy_row, "fancy").and_then(|t| cx.tree.text(t));
    expect!(c.is_some());
    if let Some(c) = c {
        expect!(c.font_strikeout);
        expect_compare!(c.letter_spacing, 2.0);
    }
});

// the wheelEnabled: off, the wheel over a control is the page's; on, a notch steps it and
// says what a key's step says.
rdil_test!(Ctl1115Common, the_wheel_steps_a_control_that_asks_for_it, {
    let mut s = screen();
    s.frames(3);
    expect_compare!(wheels(&mut s), "5 5 5 5 2 2 1 ".to_string());
    let ids = ["#wsOff", "#ws", "#wd", "#wp", "#wc", "#wt", "#wb"];
    for id in ids {
        let r = s.rect(id);
        s.hover(r.x + r.w * 0.5, r.y + r.h * 0.5);
        s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, 1.0);
        s.frames(3);
    }
    // A notch away: the Slider, the Dial and the SpinBox a step up; the ComboBox, the
    // Tumbler and the TabBar the one before. The Slider that did not ask stays, and says
    // nothing.
    expect_compare!(wheels(&mut s), "5 6 6 6 1 1 0 sdpc".to_string());
    for id in ids {
        let r = s.rect(id);
        s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, -1.0);
        s.frames(3);
    }
    expect_compare!(wheels(&mut s), "5 5 5 5 2 2 1 sdpcsdpc".to_string());
});

rdil_test_main!();
