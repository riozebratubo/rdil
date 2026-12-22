//! A ComboBox's open list shows the style's scroll bar while it holds more rows than it
//! shows, and keeps it up for as long as it is open; a list that shows every row has none
//! (DIL's tests/controls-core/combo_bar_1118_probe_dtest.cpp), against
//! screens/combo-bar-1118-probe.dil. DIL runs it in every style; so may this
//! (`--no-default-features --features tolerant,<style>`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect_compare, expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::combo_bar_1118_probe::ComboBar1118;
use rdil_ui::generated::NoUp;
use rdil_ui::{Ctx, Cx, ItemId};

type P = ComboBar1118;

fn screen() -> Screen<P> {
    rdil_test_controls::install_font();
    // material2 has no row cap: the screen cuts its 12 rows
    Screen::with(ScreenOptions { width: 400.0, height: 500.0, scale: 1.0, ..Default::default() })
}

fn run(s: &mut Screen<P>, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
    s.frames(4);
}

/// Every vertical bar in the tree under `it`.
fn collect_bars(cx: &Cx, it: Option<ItemId>, out: &mut Vec<ItemId>) {
    let Some(it) = it else { return };
    if let Some(b) = cx.tree.flickable(it).and_then(|f| f.bar(true))
        && cx.tree.scroll_bar(b).is_some()
    {
        out.push(b);
    }
    let mut i = 0;
    while let Some(k) = cx.tree.child_at(it, i) {
        collect_bars(cx, Some(k), out);
        i += 1;
    }
}

/// An open list is an overlay, outside the item tree: it is reached through the box's
/// Popup, kept by the control's root (rdil_ui::popup::popup_for).
fn bars(s: &mut Screen<P>) -> Vec<ItemId> {
    let boxes: Vec<ItemId> = s.find_all("ComboBox").iter().filter_map(|f| f.item()).collect();
    let mut out = Vec::new();
    for b in boxes {
        let content = rdil_ui::popup::popup_of(s.cx(), b).content;
        collect_bars(s.cx(), content, &mut out);
    }
    out
}

/// The open list's bar: the one over something to scroll (a closed list has no rows, so
/// its bar has nothing).
fn open_bar(s: &mut Screen<P>) -> Option<ItemId> {
    bars(s).into_iter().find(|&b| s.cx().tree.bar_size(b) < 0.999)
}

fn shown(s: &mut Screen<P>, b: ItemId) -> f32 {
    s.cx().tree.scroll_bar(b).map_or(0.0, |x| x.shown())
}

rdil_test!(ComboBar1118, a_long_list_shows_its_bar_and_keeps_it, {
    let mut s = screen();
    s.frames(4);
    run(&mut s, |k, cx, c, up| k.fn_open_long(cx, c, up));
    let n = bars(&mut s).len();
    expect2!(n >= 1, "the open list has a bar attached");
    expect_compare!(s.long_open(), true);
    let b = open_bar(&mut s);
    expect2!(b.is_some(), "the open list has more rows than it shows");
    let Some(b) = b else { return };
    let v = shown(&mut s, b);
    expect2!(v > 0.99, format!("shown as it opens: {v}"));
    // Past every style's pause and fade (Material's is 2.45 s), frames all along.
    s.frames(60 * 5);
    let v = shown(&mut s, b);
    expect2!(v > 0.99, format!("still shown 5 s later: {v}"));
});

rdil_test!(ComboBar1118, a_list_that_shows_every_row_has_none, {
    let mut s = screen();
    s.frames(4);
    run(&mut s, |k, cx, c, up| k.fn_open_short(cx, c, up));
    expect_compare!(s.short_open(), true);
    let b = open_bar(&mut s);
    expect2!(b.is_none(), "nothing to scroll");
    for b in bars(&mut s) {
        let v = shown(&mut s, b);
        expect2!(v <= 0.0, format!("no bar drawn: {v}"));
    }
});

rdil_test!(ComboBar1118, reopened_it_shows_again, {
    let mut s = screen();
    s.frames(4);
    run(&mut s, |k, cx, c, up| k.fn_open_long(cx, c, up));
    run(&mut s, |k, cx, c, up| k.fn_close_long(cx, c, up));
    expect_compare!(s.long_open(), false);
    s.frames(60 * 3);
    run(&mut s, |k, cx, c, up| k.fn_open_long(cx, c, up));
    let b = open_bar(&mut s);
    let v = b.map_or(0.0, |b| shown(&mut s, b));
    expect2!(b.is_some() && v > 0.99, format!("shown again as it reopens ({v})"));
});

rdil_test_main!();
