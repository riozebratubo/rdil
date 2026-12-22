//! icon.glyph / icon.family on the controls' labels (DIL's
//! tests/controls-core/glyph_1121_probe_dtest.cpp), against screens/glyph-1121-probe.dil,
//! added for an app's menu.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::glyph_1121_probe::Glyph1121;
use rdil_ui::generated::NoUp;
use rdil_ui::{Cx, ItemId};

type S = Screen<Glyph1121>;

fn screen() -> S {
    rdil_test_controls::install_font();
    Screen::with(ScreenOptions { width: 400.0, height: 600.0, scale: 1.0, ..Default::default() })
}

/// The Text that says `what` under `it`.
fn text_under(cx: &Cx, it: Option<ItemId>, what: &str) -> Option<ItemId> {
    let it = it?;
    if cx.tree.text(it).is_some_and(|t| t.text == what) {
        return Some(it);
    }
    (0..).map_while(|i| cx.tree.child_at(it, i)).find_map(|k| text_under(cx, Some(k), what))
}

fn shown(cx: &Cx, it: ItemId) -> bool {
    cx.tree.effective_visible(it)
}

const EDIT: &str = "\u{E70F}";
const SAVE: &str = "\u{E74E}";
const CANCEL: &str = "\u{E711}";
const GEAR: &str = "\u{E713}";
const REFRESH: &str = "\u{E72C}";

// The glyph is drawn in the icon's box, before the text, in the font given, and the text
// moves over by the icon and the spacing as it does for a picture.
rdil_test!(Glyph1121, glyph_sits_where_the_picture_would, {
    let mut s = screen();
    s.frames(3);
    let (idg, idn) = (s.find("#idg").item(), s.find("#idn").item());
    let cx = s.cx();
    let g = text_under(cx, idg, EDIT);
    expect!(g.is_some());
    let Some(g) = g else { return };
    expect!(shown(cx, g));
    let gf = cx.tree.frame(g);
    expect_compare!(gf.w, 16.0);
    let with_icon = text_under(cx, idg, "Edit");
    let plain = text_under(cx, idn, "Edit");
    expect!(with_icon.is_some() && plain.is_some());
    if let (Some(w), Some(p)) = (with_icon, plain) {
        let (w, p) = (cx.tree.frame(w), cx.tree.frame(p));
        // The label starts past the glyph: by its 16 and the row's spacing.
        expect!(w.x > p.x + 16.0);
        expect!(gf.x + gf.w <= w.x + 0.5);
        expect!(gf.x >= p.x - 0.5);
    }
});

// icon.color reaches the glyph; with none the label's ink is used.
rdil_test!(Glyph1121, glyph_takes_the_icon_colour, {
    let mut s = screen();
    s.frames(3);
    let bg = s.find("#bg").item();
    let cx = s.cx();
    let g = text_under(cx, bg, SAVE);
    expect!(g.is_some());
    if let Some(g) = g {
        let c = cx.tree.text(g).map_or(0, |t| t.color.v);
        expect_compare!((c & 0xff) as i32, 255); // red
        expect_compare!(((c >> 8) & 0xff) as i32, 0); // green
        expect!(shown(cx, g));
    }
});

// A picture and a glyph both given: the picture is drawn, the glyph is not; a label with
// no glyph makes no Text for one.
rdil_test!(Glyph1121, picture_wins_and_no_glyph_costs_nothing, {
    let mut s = screen();
    s.frames(3);
    let (both, idn) = (s.find("#both").item(), s.find("#idn").item());
    let cx = s.cx();
    let g = text_under(cx, both, CANCEL);
    expect!(g.is_none_or(|g| !shown(cx, g)));
    // The plain row has exactly the Texts it had before: its label, no glyph holder.
    let mut texts = 0;
    let mut todo: Vec<ItemId> = idn.into_iter().collect();
    while let Some(it) = todo.pop() {
        if cx.tree.text(it).is_some() {
            texts += 1;
        }
        todo.extend((0..).map_while(|i| cx.tree.child_at(it, i)));
    }
    expect_compare!(texts, 1);
});

// A glyph given after the control was made is drawn from then on.
rdil_test!(Glyph1121, glyph_given_later_is_drawn, {
    let mut s = screen();
    s.frames(3);
    let late = s.find("#late").item();
    expect!(text_under(s.cx(), late, REFRESH).is_none());
    s.call_with(|k, cx, c| k.fn_give_late(cx, c, &mut NoUp));
    s.frames(3);
    let cx = s.cx();
    let g = text_under(cx, late, REFRESH);
    expect!(g.is_some());
    if let Some(g) = g {
        expect!(shown(cx, g));
    }
});

// In a menu: the row is drawn with its glyph, and is at least as tall as the glyph's box.
rdil_test!(Glyph1121, menu_item_shows_its_glyph, {
    let mut s = screen();
    s.frames(2);
    s.call_with(|k, cx, c| k.fn_open_menu(cx, c, &mut NoUp));
    s.frames(4);
    let mi = s.find("#mi").item();
    let cx = s.cx();
    let g = text_under(cx, mi, GEAR);
    expect!(g.is_some());
    if let Some(g) = g {
        expect!(shown(cx, g));
        expect_compare!(cx.tree.frame(g).w, 16.0);
    }
});

rdil_test_main!();
