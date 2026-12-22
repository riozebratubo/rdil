//! v10 stage 1: Button under either style (DIL's tests/controls-core/controls_dtest.cpp),
//! against screens/controls-test.dil, at scale 1 and 16 ms frames.

#[path = "support.rs"]
mod support;

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_test::ControlsTest;
use rdil_test_controls::style::theme::Theme;
use rdil_ui::generated::NoUp;
use rdil_ui::{Color, Cx, ItemId, Rect};
use support::{kid, text_in};

type S = Screen<ControlsTest>;

fn screen() -> S {
    rdil_test_controls::install_font();
    let mut s: S = Screen::with(ScreenOptions { width: 400.0, height: 1400.0, scale: 1.0, dt: 0.016, start: 0.0 });
    s.frames(3);
    s
}

fn child(s: &mut S, i: usize) -> Option<ItemId> {
    let root = s.root();
    s.cx().tree.child_at(root, i)
}

fn kids_n(cx: &Cx, it: Option<ItemId>) -> usize {
    it.map_or(0, |i| (0..).take_while(|&k| cx.tree.child_at(i, k).is_some()).count())
}

fn hex(c: Color) -> String {
    let v = c.v;
    format!("#{:02x}{:02x}{:02x}{:02x}", v & 0xff, (v >> 8) & 0xff, (v >> 16) & 0xff, (v >> 24) & 0xff)
}

/// Where a Button keeps its parts: ButtonBase's come first (the press area and its two
/// timers), then the background holder, then the label.
const ART: usize = 3;
const LABEL: usize = 4;

fn panel_color(cx: &Cx, it: Option<ItemId>) -> Option<Color> {
    it.and_then(|i| cx.tree.get(i)).and_then(|n| n.container()).map(|c| c.panel.color)
}

/// What a Button's background holder shows: the style's art -- inside the Item that turns
/// it over for a mirrored DelayButton -- or a replacement, which the holder holds itself.
fn fill_of(cx: &Cx, button: Option<ItemId>) -> Color {
    let art = kid(cx, kid(cx, button, ART), 0);
    let mut p = panel_color(cx, art);
    if let Some(inner) = panel_color(cx, kid(cx, art, 0))
        && p.is_none_or(|c| c.v == 0)
    {
        p = Some(inner);
    }
    p.unwrap_or_default()
}

fn label_of(cx: &Cx, button: Option<ItemId>) -> String {
    text_in(cx, kid(cx, button, LABEL)).and_then(|t| cx.tree.text(t)).map_or_else(|| "(none)".to_string(), |t| t.text.clone())
}

fn ink_of(cx: &Cx, button: Option<ItemId>) -> Color {
    text_in(cx, kid(cx, button, LABEL)).and_then(|t| cx.tree.text(t)).map_or(Color::default(), |t| t.color)
}

fn frame(cx: &Cx, it: Option<ItemId>) -> Rect {
    it.map_or(Rect::default(), |i| cx.tree.frame(i))
}

fn press(s: &mut S, it: Option<ItemId>, held: usize) {
    let r = frame(s.cx(), it);
    s.press(1, r.x + r.w * 0.5, r.y + r.h * 0.5);
    if held > 1 {
        s.frames(held - 1);
    }
}

fn release(s: &mut S, it: Option<ItemId>) {
    let r = frame(s.cx(), it);
    s.release(1, r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.frames(2);
}

fn tap(s: &mut S, it: Option<ItemId>) {
    press(s, it, 1);
    release(s, it);
}

#[cfg(feature = "material")]
const SIMPLE: bool = false;
#[cfg(not(feature = "material"))]
const SIMPLE: bool = cfg!(feature = "simple");

rdil_test!(Controls, taps, {
    let mut s = screen();
    let c3 = child(&mut s, 3);
    tap(&mut s, c3);
    expect2!(s.c() == 1, "a Rectangle's onClicked");
    let c2 = child(&mut s, 2);
    let area = kid(s.cx(), c2, 0);
    tap(&mut s, area);
    expect2!(s.b() == 1, "a MouseArea's onClicked");
    let c1 = child(&mut s, 1);
    tap(&mut s, c1);
    expect2!(s.a() == 1, "a Button's clicked");
    let c4 = child(&mut s, 4);
    let cx = s.cx();
    let inner = kid(cx, kid(cx, c4, 0), 0);
    tap(&mut s, inner);
    expect2!(s.d() == 1, "a Button in a ScrollView");
    // Checkable: toggled, and checked flips.
    let toggle = child(&mut s, 5);
    tap(&mut s, toggle);
    expect2!(s.toggles() == 1, "toggled once");
    let (got, want) = (hex(fill_of(s.cx(), toggle)), hex(Theme::checked_button_color(s.cx())));
    expect2!(got == want, format!("checked draws the checked colour ({got} vs {want})"));
    tap(&mut s, toggle);
    expect2!(s.toggles() == 2, "toggled twice");
    let (got, want) = (hex(fill_of(s.cx(), toggle)), hex(Theme::button_color(s.cx())));
    expect2!(got == want, format!("unchecked draws the plain colour ({got} vs {want})"));
    // Disabled: no click, the disabled colours.
    let dead = child(&mut s, 6);
    tap(&mut s, dead);
    expect2!(s.dead() == 0, "a disabled Button does not click");
    let (got, want) = (hex(fill_of(s.cx(), dead)), hex(Theme::disabled_button_color(s.cx())));
    expect2!(got == want, format!("disabled background ({got} vs {want})"));
    let (got, want) = (hex(ink_of(s.cx(), dead)), hex(Theme::disabled_button_text_color(s.cx())));
    expect2!(got == want, format!("disabled text ({got} vs {want})"));
    // A replaced background: the screen's own element, following `down`.
    let own = child(&mut s, 7);
    let cx = s.cx();
    let n = kids_n(cx, kid(cx, own, ART));
    expect2!(n == 1, format!("the holder has one child ({n})"));
    let got = hex(fill_of(s.cx(), own));
    expect2!(got == "#0000ffff", format!("the replacement is drawn ({got})"));
    press(&mut s, own, 2);
    let got = hex(fill_of(s.cx(), own));
    expect2!(got == "#00ff00ff", format!("the replacement reads the Button's down ({got})"));
    release(&mut s, own);
    expect2!(hex(fill_of(s.cx(), own)) == "#0000ffff", "and back up");
    // A colour given to a themed property.
    let coloured = child(&mut s, 8);
    expect2!(hex(fill_of(s.cx(), coloured)) == "#ff0000ff", "background given a colour");
    expect2!(hex(ink_of(s.cx(), coloured)) == "#00ffffff", "textColor given a colour");
    // A replaced label.
    let c9 = child(&mut s, 9);
    let l = label_of(s.cx(), c9);
    expect2!(l == "mine Labelled", format!("contentItem replaced ({l})"));
    expect2!(frame(s.cx(), c9).h >= 20.0, "a replaced label still sizes the Button");
    // Pressed: the style's art gets the down state; a given `down` holds it.
    let plain = child(&mut s, 1);
    expect2!(label_of(s.cx(), plain) == "Button", "the default label");
    let pf = frame(s.cx(), plain);
    expect2!(pf.w > 40.0 && pf.h >= if SIMPLE { 30.0 } else { 40.0 }, format!("the Button's size (got {pf:?})"));
    // A replaced label wider than the style's own: the button grows to it.
    {
        let w = child(&mut s, 13);
        let cx = s.cx();
        let t = text_in(cx, kid(cx, w, LABEL));
        expect2!(t.is_some(), "the wide button has its own label");
        if let Some(t) = t {
            let cw = cx.tree.text(t).map_or(0.0, |x| x.content_width());
            let (wf, tf) = (frame(cx, w), cx.tree.frame(t));
            expect2!(wf.w >= cw, format!("a Button is at least as wide as the label put in it (button {}, label {cw})", wf.w));
            expect2!(tf.w >= cw, "...and the label is not squeezed");
        }
    }
    // Auto-repeat: a click after the delay, then one per interval, and one more on the
    // release.
    let rep = child(&mut s, 11);
    press(&mut s, rep, 50); // 800 ms
    let got = s.repeats();
    expect2!((5..=7).contains(&got), format!("auto-repeat clicks while held (got {got})"));
    release(&mut s, rep);
    expect2!(s.repeats() == got + 1, format!("the release clicks once more ({} after {got})", s.repeats()));
    let got = s.repeats();
    tap(&mut s, rep);
    expect2!(s.repeats() == got + 1, "a short tap clicks once");
});

rdil_test!(Controls, theme, {
    let mut s = screen();
    Theme::set_dark(s.cx(), false);
    s.frames(2);
    let win = child(&mut s, 10);
    let light_window = hex(Theme::window(s.cx()));
    let wp = |s: &mut S| hex(panel_color(s.cx(), win).unwrap_or_default());
    expect2!(wp(&mut s) == light_window, "light window colour");
    let c1 = child(&mut s, 1);
    let light_button = hex(fill_of(s.cx(), c1));
    expect2!(light_button == hex(Theme::button_color(s.cx())), "light button colour");
    // From Rust.
    Theme::set_dark(s.cx(), true);
    s.frames(2);
    expect2!(wp(&mut s) == hex(Theme::window(s.cx())), "dark window colour");
    expect2!(wp(&mut s) != light_window, "the window changed colour");
    expect2!(hex(fill_of(s.cx(), c1)) == hex(Theme::button_color(s.cx())), "dark button colour");
    expect2!(hex(ink_of(s.cx(), c1)) == hex(Theme::button_text_color(s.cx())), "dark button text");
    if cfg!(feature = "material") {
        expect2!(hex(Theme::primary(s.cx())) == "#d0bcffff", format!("Material dark primary ({})", hex(Theme::primary(s.cx()))));
        expect2!(hex(Theme::surface(s.cx())) == "#141218ff", "Material dark surface");
        expect2!(hex(Theme::disabled_text(s.cx())) == "#e6e0e961", format!("disabledText is 38% of onSurface ({})", hex(Theme::disabled_text(s.cx()))));
    } else if SIMPLE {
        expect2!(hex(Theme::primary(s.cx())) == "#a48bffff", "Simple dark primary");
        expect2!(hex(Theme::surface(s.cx())) == "#15151cff", "Simple dark surface");
    }
    // From a handler.
    s.call_with(|k, cx, c| k.fn_flip_theme(cx, c, &mut NoUp));
    expect2!(!Theme::dark(s.cx()), "the handler switched to light");
    expect2!(wp(&mut s) == light_window, "light again");
    // An accent.
    Theme::set_accent_light(s.cx(), Color::rgba(0, 0x6a, 0x6a, 255));
    s.frames(2);
    expect2!(hex(Theme::primary(s.cx())) == "#006a6aff", format!("primary follows the accent ({})", hex(Theme::primary(s.cx()))));
    Theme::set_accent_light(s.cx(), Color::rgba(0x7a, 0x5a, 0xf0, 255));
    s.frames(1);
});

rdil_test_main!();
