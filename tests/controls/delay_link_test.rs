//! A DelayButton and a DelayToolButton given a `progressBar` draw no progress of their own
//! and fill that bar instead (scaled to its range); one without draws its own; a
//! DelayToolButton is sized as a ToolButton beside it; and a bar filling the Item that
//! fills a ToolBar covers the whole row, over the buttons (DIL's
//! tests/controls-core/delay_link_dtest.cpp), against screens/delay-link-test.dil.

#[path = "support.rs"]
mod support;

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::delay_link_test::DelayLinkTest;
use rdil_ui::Rect;
use support::{flag, num};

type S = Screen<DelayLinkTest>;

fn screen() -> S {
    rdil_test_controls::install_font();
    Screen::with(ScreenOptions { width: 400.0, height: 600.0, scale: 1.0, dt: 0.016, start: 0.0 })
}

fn near(got: f64, want: f64, slack: f64) -> bool {
    got >= want - slack && got <= want + slack
}

fn mid(r: Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

rdil_test!(DelayLink, plain_draws_its_own, {
    let mut s = screen();
    s.frames(2);
    let (x, y) = mid(s.rect("#plain"));
    s.press(1, x, y);
    s.frames(6);
    let p = num(&mut s, "#plain", "progress");
    expect2!(p > 0.2 && p < 0.8, format!("a held DelayButton is partway after ~100 of 200 ms ({p})"));
    let shown = num(&mut s, "#plain", "dil_shownProgress");
    expect2!(near(shown, p, 0.001), format!("without a progressBar it draws the progress itself ({shown} vs {p})"));
    expect2!(!flag(&mut s, "#plain", "dil_external"), "and it names no bar");
    let v = num(&mut s, "#linkedBar", "value");
    expect2!(near(v, 10.0, 0.001), format!("another button's bar is left alone ({v})"));
    s.release(1, x, y);
    s.frames(20);
    let p = num(&mut s, "#plain", "progress");
    expect2!(near(p, 0.0, 0.001), format!("let go early, it springs back ({p})"));
    expect2!(s.plain_acts() == 0, "without activating");
});

rdil_test!(DelayLink, linked_fills_the_bar, {
    let mut s = screen();
    s.frames(2);
    expect2!(flag(&mut s, "#linked", "dil_external"), "a DelayButton given a progressBar knows it");
    let (x, y) = mid(s.rect("#linked"));
    s.press(1, x, y);
    s.frames(6);
    let p = num(&mut s, "#linked", "progress");
    expect2!(p > 0.2 && p < 0.8, format!("the linked button's hold runs as usual ({p})"));
    let shown = num(&mut s, "#linked", "dil_shownProgress");
    expect2!(near(shown, 0.0, 0.001), format!("but it draws none of it itself ({shown})"));
    let v = num(&mut s, "#linkedBar", "value");
    expect2!(near(v, 10.0 + 10.0 * p, 0.01), format!("the bar shows it, scaled to 10..20 ({v} for {p})"));
    s.frames(20);
    expect2!(s.linked_acts() == 1, "held to the end, it activates");
    let v = num(&mut s, "#linkedBar", "value");
    expect2!(near(v, 20.0, 0.001), format!("with the bar full ({v})"));
    s.release(1, x, y);
    s.frames(2);
    expect2!(flag(&mut s, "#linked", "checked"), "the release after a full hold checks it, as the does");
    let v = num(&mut s, "#linkedBar", "value");
    expect2!(near(v, 20.0, 0.001), format!("and the bar stays full while checked ({v})"));
    s.tap_at(x, y);
    s.frames(20);
    expect2!(!flag(&mut s, "#linked", "checked"), "a click unchecks it");
    let v = num(&mut s, "#linkedBar", "value");
    expect2!(near(v, 10.0, 0.001), format!("and the bar drains back with it ({v})"));
});

rdil_test!(DelayLink, tool_button_over_tool_bar, {
    let mut s = screen();
    s.frames(2);
    let t = s.rect("#tool");
    let r = s.rect("#toolRef");
    expect2!(near(t.h.into(), r.h.into(), 0.5), format!("a DelayToolButton is as tall as the ToolButton beside it ({} vs {})", t.h, r.h));
    expect2!(near(t.w.into(), r.w.into(), 0.5), format!("and as wide, holding one glyph ({} vs {})", t.w, r.w));
    expect2!(flag(&mut s, "#tool", "flat"), "it is flat, as a ToolButton is");
    let bar = s.rect("#toolBar");
    // (to a hundredth: 352.44757 + 33.55245 is 386.00002 beside a bar ending at 386)
    let e = 0.01;
    expect2!(bar.x <= t.x + e && bar.x + bar.w + e >= t.x + t.w && bar.y <= t.y + e && bar.y + bar.h + e >= t.y + t.h, "the overlay bar covers the tool button");
    let whole = s.rect("#bar");
    expect2!(bar.x <= r.x && bar.w > whole.w * 0.9, "and runs across the whole tool bar");
    let (x, y) = mid(t);
    s.press(1, x, y);
    s.frames(6);
    let p = num(&mut s, "#tool", "progress");
    expect2!(p > 0.2 && p < 0.8, format!("a held DelayToolButton is partway ({p})"));
    let shown = num(&mut s, "#tool", "dil_shownProgress");
    expect2!(near(shown, 0.0, 0.001), format!("and draws nothing on itself ({shown})"));
    let fill = s.rect("#toolFill");
    expect2!(near(fill.w.into(), f64::from(bar.w) * p, 1.0), format!("the overlay grows as far across the bar ({} vs {})", fill.w, f64::from(bar.w) * p));
    s.frames(20);
    expect2!(s.tool_acts() == 1, "held to the end, it activates");
    s.release(1, x, y);
    s.frames(20);
    expect2!(!flag(&mut s, "#tool", "checked"), "unchecked by its handler, it does not stay checked");
    let fill = s.rect("#toolFill");
    expect2!(near(fill.w.into(), 0.0, 0.5), format!("and the overlay drains away ({})", fill.w));
});

rdil_test_main!();
