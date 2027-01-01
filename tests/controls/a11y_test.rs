//! The accessibility tree reaches what the overlay draws (DIL's
//! tests/controls-a11y/overlay_a11y_dtest.cpp, against screens/overlay_a11y.dil): the tree
//! read with `a11y::tree` / `A11yTree::rebuild` as every backend reads it, the overlay's
//! layers from `popup::overlay::a11y_layers`. The controls are compiled with accessibility
//! (DIL's DIL_ACCESSIBILITY=1): `--features tolerant,a11y`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, expect2, rdil_test, rdil_test_main, verify, verify2};
use rdil_test_controls::style::overlay_a11y::{AuditA11y, ClippedA11y, OverlayA11y, ScaledA11y};
use rdil_ui::a11y::{self, A11yTree, Change, Node};
use rdil_ui::generated::NoUp;
use rdil_ui::popup::overlay::a11y_layers;
use rdil_ui::{Component, Ctx, Cx, Rect};

fn nodes<T: Component>(s: &mut Screen<T>) -> Vec<Node> {
    let root = s.root();
    let cx = s.cx();
    let layers = a11y_layers(cx, root);
    a11y::tree(&cx.tree, root, &layers)
}

fn rebuild<T: Component>(s: &mut Screen<T>, t: &mut A11yTree) -> (bool, Change) {
    let root = s.root();
    let cx = s.cx();
    let layers = a11y_layers(cx, root);
    t.rebuild(&mut cx.tree, root, &layers)
}

fn joined(nodes: &[Node]) -> String {
    nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join("|")
}

fn index_of(nodes: &[Node], name: &str) -> Option<usize> {
    nodes.iter().position(|n| n.name == name)
}

fn call<T: Component>(s: &mut Screen<T>, f: fn(&mut T, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

type O = OverlayA11y;

fn screen() -> Screen<O> {
    Screen::with(ScreenOptions::default())
}

rdil_test!(OverlayA11y, an_open_menu_is_read_after_the_page_and_gone_when_closed, {
    let mut s = screen();
    s.frames(2);
    let page = joined(&nodes(&mut s));
    compare!(page.as_str(), "File|Elsewhere");

    call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    s.frames(3);
    let open = nodes(&mut s);
    compare!(joined(&open), "File|Elsewhere|Copy|Paste|Wrap");
    // Each item a root of its own after the page, a button; the checkable one a check box.
    let Some(copy) = index_of(&open, "Copy") else { return verify!(false) };
    verify!(open[copy].parent.is_none());
    verify!(open[copy].clickable);
    let Some(wrap) = index_of(&open, "Wrap") else { return verify!(false) };
    verify!(open[wrap].checkable && open[wrap].checked);
    // Its bounds are where the menu is drawn: below the button that opened it.
    let b = open[copy].bounds;
    let file = index_of(&open, "File").map_or(Rect::default(), |i| open[i].bounds);
    verify!(b.y >= file.y);
    verify2!(b.w > 0.0 && b.h > 0.0, format!("{},{} {}x{}", b.x, b.y, b.w, b.h));

    call(&mut s, |k, cx, c, up| k.fn_close_menu(cx, c, up));
    s.frames(3);
    compare!(joined(&nodes(&mut s)), page);
});

rdil_test!(OverlayA11y, a_modal_popup_hides_the_page_and_a_non_modal_one_does_not, {
    let mut s = screen();
    s.frames(2);
    call(&mut s, |k, cx, c, up| k.fn_open_hint(cx, c, up));
    s.frames(3);
    compare!(joined(&nodes(&mut s)), "File|Elsewhere|A hint");
    // Modal over the non-modal: only the dialog can be reached.
    call(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(3);
    compare!(joined(&nodes(&mut s)), "Sure?|OK");
    call(&mut s, |k, cx, c, up| k.fn_close_dialog(cx, c, up));
    s.frames(3);
    compare!(joined(&nodes(&mut s)), "File|Elsewhere|A hint");
    call(&mut s, |k, cx, c, up| k.fn_close_hint(cx, c, up));
    s.frames(3);
    compare!(joined(&nodes(&mut s)), "File|Elsewhere");
});

rdil_test!(OverlayA11y, focus_moves_into_a_pane_and_back_to_its_opener, {
    let mut s = screen();
    s.frames(2);
    let mut t = A11yTree::default();
    let (_, ch) = rebuild(&mut s, &mut t);
    verify!(!ch.opened && !ch.closed);

    call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    s.frames(3);
    let (changed, ch) = rebuild(&mut s, &mut t);
    verify!(changed);
    verify!(ch.opened);
    verify!(!ch.closed);
    compare!(ch.focus, index_of(&t.nodes, "Copy"));
    compare!(ch.pane.as_str(), "Copy");

    // Nothing changed: nothing to announce.
    let (_, ch) = rebuild(&mut s, &mut t);
    verify!(!ch.opened && !ch.closed && ch.focus.is_none());

    call(&mut s, |k, cx, c, up| k.fn_close_menu(cx, c, up));
    s.frames(3);
    let (changed, ch) = rebuild(&mut s, &mut t);
    verify!(changed);
    verify2!(ch.closed, joined(&t.nodes));
    compare!(ch.focus, index_of(&t.nodes, "File")); // the button the menu belongs to

    // A dialog over a hint, closed: back to the hint's opener, the page.
    call(&mut s, |k, cx, c, up| k.fn_open_hint(cx, c, up));
    s.frames(3);
    let (_, ch) = rebuild(&mut s, &mut t);
    verify!(ch.opened);
    compare!(ch.focus, index_of(&t.nodes, "A hint"));
    call(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(3);
    let (_, ch) = rebuild(&mut s, &mut t);
    verify!(ch.opened);
    compare!(ch.focus, index_of(&t.nodes, "Sure?"));
    call(&mut s, |k, cx, c, up| k.fn_close_dialog(cx, c, up));
    s.frames(3);
    let (_, ch) = rebuild(&mut s, &mut t);
    verify!(ch.closed);
    call(&mut s, |k, cx, c, up| k.fn_close_hint(cx, c, up));
    s.frames(3);
});

// Review 2026-11-02h: the same nodes, moved, are a change -- Android keeps the bounds it
// was last handed.
rdil_test!(OverlayA11y, nodes_that_only_moved_are_pushed_again, {
    let mut s = screen();
    s.frames(2);
    let mut t = A11yTree::default();
    rebuild(&mut s, &mut t);
    let file = index_of(&t.nodes, "File");
    verify!(file.is_some());
    let y0 = file.map_or(0.0, |i| t.nodes[i].bounds.y);
    let (changed, ch) = rebuild(&mut s, &mut t);
    verify!(!changed); // still: nothing to push
    verify!(!ch.moved);

    call(&mut s, |k, cx, c, up| k.fn_move_page(cx, c, up));
    s.frames(2);
    let (changed, ch) = rebuild(&mut s, &mut t);
    verify2!(changed, joined(&t.nodes));
    verify!(ch.moved);
    verify!(!ch.opened && !ch.closed);
    let y1 = index_of(&t.nodes, "File").map_or(0.0, |i| t.nodes[i].bounds.y);
    verify2!(y1 > y0 + 30.0, format!("{y1}"));
    verify!(!rebuild(&mut s, &mut t).0); // and still again
});

rdil_test!(OverlayA11y, probe_frames, {
    let mut s = screen();
    s.frames(2);
    call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    for f in 0..20 {
        s.frames(1);
        let line: String = nodes(&mut s).iter().map(|n| format!("{}({}x{}{}) ", n.name, n.bounds.w as i32, n.bounds.h as i32, if n.layer.is_some() { ",L" } else { "" })).collect();
        println!("open f{f}: {line}");
    }
    call(&mut s, |k, cx, c, up| k.fn_close_menu(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_open_hint(cx, c, up));
    s.frames(3);
    let line: String = nodes(&mut s).iter().map(|n| format!("{}({},{} {}x{}) ", n.name, n.bounds.x as i32, n.bounds.y as i32, n.bounds.w as i32, n.bounds.h as i32)).collect();
    println!("hint: {line}");
    call(&mut s, |k, cx, c, up| k.fn_close_hint(cx, c, up));
    for f in 0..2 {
        s.frames(1);
        let line: String = nodes(&mut s).iter().map(|n| format!("{}{}", n.name, if n.layer.is_some() { "(L) " } else { " " })).collect();
        println!("close f{f}: {line}");
    }
});

/// What the hosts do to activate a node: a tap in the middle of its bounds.
fn activate<T: Component>(s: &mut Screen<T>, name: &str) -> Rect {
    let n = nodes(s);
    let i = index_of(&n, name);
    expect2!(i.is_some(), format!("there is a node called {name}"));
    let Some(i) = i else { return Rect::default() };
    let b = n[i].bounds;
    s.tap_at(b.x + b.w * 0.5, b.y + b.h * 0.5);
    s.frames(3);
    b
}

// Review 2026-11-13g: bounds are the part that shows, so the tap a host makes in their
// middle lands on the control they belong to.
rdil_test!(OverlayA11y, a_node_half_scrolled_out_is_where_it_shows, {
    let mut s: Screen<ClippedA11y> = Screen::with(ScreenOptions { width: 200.0, height: 300.0, scale: 1.0, ..Default::default() });
    s.frames(3);
    // 40 px up: 20 px of "Row" show under the bar.
    s.call_with(|k, cx, c| k.fn_scroll_to(cx, c, &mut NoUp, 40.0));
    s.frames(90);
    let row = activate(&mut s, "Row");
    expect2!(row.y >= 49.5 && row.y + row.h <= 250.5 && row.h > 5.0, "the row's bounds are inside the list");
    compare!(s.said(), "row ");
    // 10 px up: 20 px of "Low" show over the foot.
    s.call_with(|k, cx, c| k.fn_scroll_to(cx, c, &mut NoUp, 10.0));
    s.frames(90);
    let low = activate(&mut s, "Low");
    expect2!(low.y >= 49.5 && low.y + low.h <= 250.5 && low.h > 5.0, "the low one's bounds are inside the list");
    compare!(s.said(), "row low ");
});

rdil_test!(OverlayA11y, a_node_in_a_scaled_or_turned_holder_is_where_it_is_drawn, {
    let mut s: Screen<ScaledA11y> = Screen::with(ScreenOptions { width: 300.0, height: 300.0, scale: 1.0, ..Default::default() });
    s.frames(3);
    for name in ["Big", "Turned"] {
        activate(&mut s, name);
    }
    compare!(s.said(), "big turned ");
    // Twice the size, from the holder's corner.
    let n = nodes(&mut s);
    if let Some(i) = index_of(&n, "Big") {
        let b = n[i].bounds;
        expect2!(b.x == 40.0 && b.y == 40.0 && b.w == 120.0 && b.h >= 60.0, "the scaled button's bounds are the scaled button");
    }
});

// Controls audit 2027-01-01g.
fn named(nodes: &[Node], name: &str) -> usize {
    nodes.iter().filter(|n| n.name == name).count()
}

fn audit_screen() -> Screen<AuditA11y> {
    let mut s: Screen<AuditA11y> = Screen::with(ScreenOptions { width: 400.0, height: 700.0, scale: 1.0, ..Default::default() });
    s.set_size(400.0, 700.0);
    s.frames(5);
    s
}

rdil_test!(OverlayA11y, a_shut_drawer_is_not_read_and_a_swipe_row_is_read_once, {
    let mut s = audit_screen();
    let shut = nodes(&mut s);
    compare!(named(&shut, "Inbox"), 0);
    compare!(named(&shut, "Swipe"), 1);
    call(&mut s, |k, cx, c, up| k.fn_open_drawer(cx, c, up));
    s.advance(900);
    s.frames(5);
    compare!(named(&nodes(&mut s), "Inbox"), 1);
});

rdil_test!(OverlayA11y, a_date_dialog_is_named_and_says_nothing_twice, {
    let mut s = audit_screen();
    call(&mut s, |k, cx, c, up| k.fn_open_date(cx, c, up));
    s.advance(900);
    s.frames(5);
    let open = nodes(&mut s);
    let dlg = index_of(&open, "Select date");
    expect2!(dlg.is_some_and(|i| open[i].role == a11y::Role::Dialog), "the dialog is named by its title");
    compare!(named(&open, "Select date"), 1);
    // A day is its date in full, once: its number is not a node of its own.
    compare!(named(&open, "21"), 0);
    // The page under a modal dialog is not there.
    compare!(named(&open, "Swipe"), 0);
});

rdil_test_main!();
