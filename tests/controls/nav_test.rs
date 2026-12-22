//! v10 stage 5: an ApplicationWindow with a ToolBar header, a TabBar footer and a StackView
//! of pages, a SwipeView with a PageIndicator, a SplitView of two panes (DIL's
//! tests/controls-core/nav_dtest.cpp), against screens/nav-test.dil, 400 x 1000 at scale 1.

#[path = "support.rs"]
mod support;

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::nav_test::NavTest;
use rdil_test_controls::style::theme::Theme;
use rdil_ui::keys::Key_Back;
use rdil_ui::{ItemId, Rect};
use support::kid;

type S = Screen<NavTest>;

fn screen(n: usize) -> S {
    rdil_test_controls::install_font();
    let mut s: S = Screen::with(ScreenOptions { width: 400.0, height: 1000.0, scale: 1.0, dt: 0.016, start: 0.0 });
    s.frames(n - 1);
    s
}

fn near(got: f32, want: f32, tol: f32) -> bool {
    (got - want).abs() <= tol
}

fn tap(s: &mut S, sel: &str) {
    let r = s.rect(sel);
    s.tap_at(r.x + r.w * 0.5, r.y + r.h * 0.5);
}

fn tap_rect(s: &mut S, r: Rect) {
    s.tap_at(r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// A drag along one axis, in steps, so a Flickable sees a real gesture.
fn drag(s: &mut S, x0: f32, y0: f32, x1: f32, y1: f32, steps: usize) {
    s.press(1, x0, y0);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        s.pointer_move(1, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
    }
    s.release(1, x1, y1);
}

fn int(s: &mut S, sel: &str, name: &str) -> i64 {
    s.prop(sel, name).parse().unwrap_or(-999)
}

fn yes(s: &mut S, sel: &str, name: &str) -> bool {
    s.prop(sel, name) == "true"
}

/// The item's own `visible`, as DIL's root().visible.
fn visible(s: &mut S, sel: &str) -> bool {
    let it = s.find(sel).item();
    it.and_then(|i| s.cx().tree.get(i)).is_some_and(|n| n.visible)
}

/// The item's own `x`, as DIL's root().x.
fn x_of(s: &mut S, sel: &str) -> f32 {
    let it = s.find(sel).item();
    it.and_then(|i| s.cx().tree.get(i)).map_or(f32::NAN, |n| n.x)
}

rdil_test!(Nav, window_bars, {
    let mut s = screen(6);
    let (win, head, foot) = (s.rect("#win"), s.rect("#topBar"), s.rect("#bar"));
    let (tool_h, tab_h) = (Theme::tool_bar_height(s.cx()) as f32, Theme::tab_height(s.cx()) as f32);
    expect2!(near(win.w, 400.0, 0.5), "an ApplicationWindow fills the width it is given");
    expect2!(near(win.h, 380.0, 0.5), format!("and takes the height it was given ({})", win.h));
    expect2!(near(head.y, win.y, 0.5), "its header is at the top");
    expect2!(near(head.w, 400.0, 0.5), "as wide as the window");
    expect2!(near(head.h, tool_h, 0.5), format!("a ToolBar is the theme's height ({} vs {tool_h})", head.h));
    expect2!(near(foot.y + foot.h, win.y + win.h, 0.5), "its footer is at the bottom");
    expect2!(near(foot.h, tab_h, 0.5), format!("a TabBar is the theme's tab height ({} vs {tab_h})", foot.h));
    // The page between them: as wide as the window, and exactly the room the two bars
    // leave.
    let page = s.rect("#home");
    expect2!(near(page.y, head.y + head.h, 0.5), "the page starts under the header");
    expect2!(near(page.h, win.h - head.h - foot.h, 0.5), "and ends where the footer starts");
    // A Page's own header, inside the page.
    let inner = s.rect("#homeBar");
    expect2!(near(inner.y, page.y, 0.5), "a Page's header sits at the top of the page");
    expect2!(near(inner.w, page.w, 0.5), "and fills its width");
    // What is written in the toolbar is laid out in a row.
    let (menu, title) = (s.rect("#menuButton"), s.rect("#topTitle"));
    expect2!(menu.x < title.x, "a ToolBar lays what is in it out in a row");
    expect2!(title.w > 200.0, "and a stretching label takes what is left");
    expect2!(menu.y >= head.y - 0.5 && menu.y + menu.h <= head.y + head.h + 0.5, "and nothing in it sticks out of the bar");
});

rdil_test!(Nav, tabs, {
    let mut s = screen(6);
    expect2!(int(&mut s, "#bar", "count") == 3, "a TabBar counts the tabs written inside it");
    let (a, b, c) = (s.rect("#tabAll"), s.rect("#tabUnread"), s.rect("#tabDone"));
    let tab_h = Theme::tab_height(s.cx()) as f32;
    expect2!(near(a.w, 400.0 / 3.0, 1.0), "every tab is the same width");
    expect2!(near(b.w, 400.0 / 3.0, 1.0), "every tab is the same width (2)");
    expect2!(near(c.w, 400.0 / 3.0, 1.0), "every tab is the same width (3)");
    expect2!(near(b.x, a.x + a.w, 1.0), "and they run across the bar");
    expect2!(near(c.x, b.x + b.w, 1.0), "and they run across the bar (2)");
    expect2!(near(a.h, tab_h, 0.5), "a tab is as tall as the bar");
    expect2!(yes(&mut s, "#tabAll", "checked"), "the first tab is the one the bar starts on");
    expect2!(!yes(&mut s, "#tabUnread", "checked"), "and the others are not");
    // The line under the current tab: as wide as a tab, at its left edge.
    let bar = s.find("#bar").item();
    let cx = s.cx();
    let n = bar.map_or(0, |b| (0..).take_while(|&i| cx.tree.child_at(b, i).is_some()).count());
    let line: Option<ItemId> = if n > 0 { kid(cx, bar, n - 1) } else { None };
    let lf = line.map_or(Rect::default(), |l| cx.tree.frame(l));
    expect2!(near(lf.w, a.w, 1.0), format!("the line under the tabs is one tab wide ({})", lf.w));
    expect2!(near(lf.x, a.x, 1.0), "and starts where the current tab does");
    // Tapping the third tab moves the bar, checks that tab and unchecks the one that was on.
    tap(&mut s, "#tabDone");
    s.frames(20);
    expect2!(int(&mut s, "#bar", "currentIndex") == 2, "tapping a tab moves the bar's currentIndex");
    expect2!(yes(&mut s, "#tabDone", "checked"), "the tapped tab is checked");
    expect2!(!yes(&mut s, "#tabAll", "checked"), "and the tab that was on is not");
    expect2!(s.tab_taps() == 1, "a tab's own onClicked ran");
    let lf = line.map_or(Rect::default(), |l| s.cx().tree.frame(l));
    expect2!(near(lf.x, c.x, 2.0), format!("the line has moved under it ({} vs {})", lf.x, c.x));
    // Writing the index the other way round checks the tab it names.
    s.set_prop("#bar", "currentIndex", rdil_ui::reflect::Value::Int(1));
    s.frames(20);
    expect2!(yes(&mut s, "#tabUnread", "checked"), "writing currentIndex checks that tab");
    expect2!(!yes(&mut s, "#tabDone", "checked"), "and unchecks the one before");
});

rdil_test!(Nav, stack, {
    let mut s = screen(6);
    expect2!(int(&mut s, "#stack", "depth") == 1, "a StackView starts with its initialItem alone");
    expect2!(s.home_activated() == 1, format!("StackView.onActivated runs for the initial page ({})", s.home_activated()));
    expect2!(s.detail_activated() == 0, "and not for a page nobody pushed");
    expect2!(visible(&mut s, "#home"), "the page it starts on is shown");
    expect2!(!visible(&mut s, "#detail"), "and the pages under nobody are not");
    expect2!(!visible(&mut s, "#other"), "and the pages under nobody are not (2)");
    let (bx, home) = (s.rect("#stack"), s.rect("#home"));
    expect2!(near(home.w, bx.w, 0.5), "a page is as wide as the view");
    expect2!(near(home.h, bx.h, 0.5), "and as tall");
    // Pushing: the new page comes in from the trailing edge, over the one it was pushed
    // onto, and both are drawn while it moves.
    tap(&mut s, "#toDetail");
    s.frame();
    expect2!(int(&mut s, "#stack", "depth") == 2, "pushing a page puts it on the stack");
    expect2!(s.pushes() == 1, "and the button's own handler ran");
    expect2!(s.detail_activated() == 1, "StackView.onActivated runs for the pushed page");
    expect2!(yes(&mut s, "#stack", "busy"), "the transition is running");
    expect2!(visible(&mut s, "#detail") && visible(&mut s, "#home"), "both pages are drawn while it slides");
    let x = x_of(&mut s, "#detail");
    expect2!(x > 10.0, format!("the new page starts off to the side ({x})"));
    s.frames(40);
    expect2!(!yes(&mut s, "#stack", "busy"), "the transition ends");
    expect2!(near(x_of(&mut s, "#detail"), 0.0, 0.5), "and leaves the new page over the view");
    expect2!(!visible(&mut s, "#home"), "the page below is no longer drawn");
    // The back key pops it, and the app keeps the key.
    s.key(Key_Back, 0, "");
    s.frames(40);
    expect2!(int(&mut s, "#stack", "depth") == 1, "the back key pops a StackView");
    expect2!(s.detail_deactivated() == 1 && s.detail_removed() == 1, "a popped page hears StackView.onDeactivated and onRemoved");
    expect2!(s.home_activated() == 2, "and the page it uncovers onActivated");
    expect2!(visible(&mut s, "#home"), "and the page below is shown again");
    expect2!(near(x_of(&mut s, "#home"), 0.0, 0.5), "in its place");
    expect2!(!visible(&mut s, "#detail"), "and the page that left is gone");
    // Popping the last page does nothing: there is always one.
    s.key(Key_Back, 0, "");
    s.frames(10);
    expect2!(int(&mut s, "#stack", "depth") == 1, "the first page is never popped");
    // replace() swaps the top page for another, leaving the depth alone.
    tap(&mut s, "#toDetail");
    s.frames(40);
    tap(&mut s, "#swapButton");
    s.frames(40);
    expect2!(int(&mut s, "#stack", "depth") == 2, "replace() leaves the depth where it was");
    expect2!(s.detail_activated() == 2 && s.detail_removed() == 2, "a replaced page hears onRemoved too");
    expect2!(visible(&mut s, "#other"), "and shows the page it was given");
    expect2!(!visible(&mut s, "#detail"), "and not the one it took off");
    expect2!(near(x_of(&mut s, "#other"), 0.0, 0.5), "over the view");
    // Back from there goes to the page underneath, which is the first one.
    s.key(Key_Back, 0, "");
    s.frames(40);
    expect2!(int(&mut s, "#stack", "depth") == 1, "and back from a replaced page goes below it");
    expect2!(visible(&mut s, "#home"), "to the first page");
});

rdil_test!(Nav, stack_move, {
    let mut s = screen(6);
    tap(&mut s, "#toDetail");
    s.frames(40);
    expect2!(int(&mut s, "#stack", "depth") == 2, "the page is pushed on the first stack");
    let removed = s.detail_removed();
    // Pushed on the other stack: it leaves the first, which shows what was under it.
    tap(&mut s, "#moveButton");
    s.frames(4);
    expect2!(int(&mut s, "#stack", "depth") == 1, "a page pushed on another stack leaves this one");
    expect2!(int(&mut s, "#side", "depth") == 2, "and is on the other");
    expect2!(s.detail_at_side() == 1 && s.detail_at_stack() == -1, format!("indexOf says where it is ({} {})", s.detail_at_side(), s.detail_at_stack()));
    expect2!(s.detail_removed() == removed + 1, "the stack it left says onRemoved");
    expect2!(visible(&mut s, "#home"), "the first stack shows its page again");
    expect2!(visible(&mut s, "#detail"), "the moved page is shown");
    let (side, det) = (s.rect("#side"), s.rect("#detail"));
    expect2!(near(det.y, side.y, 0.5), "inside the other stack");
    expect2!(near(det.h, side.h, 0.5), "at its size");
    expect2!(!visible(&mut s, "#sideHome"), "over that stack's own page");
    // And back again, by a button on the moved page itself.
    tap(&mut s, "#moveBackButton");
    s.frames(4);
    expect2!(int(&mut s, "#side", "depth") == 1 && int(&mut s, "#stack", "depth") == 2, "it moves back");
    expect2!(visible(&mut s, "#sideHome"), "the other stack shows its own page again");
    let (bx, det) = (s.rect("#stack"), s.rect("#detail"));
    expect2!(near(det.y, bx.y, 0.5), "inside the first stack again");
    // The back key pops it from where it is now.
    s.key(Key_Back, 0, "");
    s.frames(40);
    expect2!(int(&mut s, "#stack", "depth") == 1, "and the back key pops it there");
});

rdil_test!(Nav, pager, {
    let mut s = screen(8);
    expect2!(int(&mut s, "#pager", "count") == 3, "a SwipeView counts the pages written inside it");
    let bx = s.rect("#pager");
    expect2!(near(bx.w, 400.0, 0.5), "it fills the width it is given");
    expect2!(near(bx.h, 160.0, 0.5), "and takes the height it was given");
    let (p0, p1) = (s.rect("#p0"), s.rect("#p1"));
    expect2!(near(p0.w, bx.w, 0.5), "each page is as wide as the view");
    expect2!(near(p1.w, bx.w, 0.5), "each page is as wide as the view (2)");
    expect2!(near(p1.x - p0.x, bx.w, 0.5), "and they sit side by side");
    expect2!(near(p0.x, bx.x, 0.5), "with the first one in view");
    // The dots: one per page, the first one filled in.
    expect2!(int(&mut s, "#dots", "count") == 3, "a PageIndicator takes its count from the view");
    expect2!(int(&mut s, "#dots", "currentIndex") == 0, "and starts where the view is");
    // A drag across it moves to the next page, slowly enough to stay under the flick
    // threshold.
    let y = bx.y + bx.h * 0.5;
    drag(&mut s, bx.x + bx.w - 40.0, y, bx.x + 40.0, y, 40);
    // Settling goes on from where the finger left the page, not from the start.
    let mut farthest = 0.0f32;
    for _ in 0..40 {
        s.frame();
        farthest = farthest.max(s.rect("#p1").x - bx.x);
    }
    expect2!(farthest < bx.w * 0.5, format!("and settles from where the finger left it, not from the start ({farthest})"));
    expect2!(int(&mut s, "#pager", "currentIndex") == 1, "dragging across a SwipeView turns the page");
    expect2!(near(s.rect("#p1").x, bx.x, 1.5), "and settles it over the view");
    expect2!(int(&mut s, "#dots", "currentIndex") == 1, "and the dots follow");
    // A short drag that does not get halfway springs back.
    drag(&mut s, bx.x + bx.w - 40.0, y, bx.x + bx.w - 70.0, y, 8);
    s.frames(40);
    expect2!(int(&mut s, "#pager", "currentIndex") == 1, "a nudge that gets nowhere springs back");
    expect2!(near(s.rect("#p1").x, bx.x, 1.5), "onto the page it was on");
    // Tapping the third dot goes there.
    let dots = s.find("#dots").item();
    let cx = s.cx();
    let third = kid(cx, kid(cx, dots, 0), 2);
    expect2!(third.is_some(), "the third dot is there to tap");
    if let Some(t) = third {
        let r = s.cx().tree.frame(t);
        tap_rect(&mut s, r);
        s.frames(40);
        expect2!(int(&mut s, "#dots", "currentIndex") == 2, "tapping a dot goes to that page");
        expect2!(int(&mut s, "#pager", "currentIndex") == 2, "and the view is on it");
        expect2!(near(s.rect("#p2").x, bx.x, 1.5), "with that page over the view");
    }
});

rdil_test!(Nav, split, {
    let mut s = screen(8);
    expect2!(int(&mut s, "#split", "count") == 2, "a SplitView counts its panes");
    let handle = Theme::split_handle_width(s.cx()) as f32;
    let (bx, a, b) = (s.rect("#split"), s.rect("#left"), s.rect("#right"));
    expect2!(near(a.w, 120.0, 1.0), format!("a pane gets the room its implicitWidth asks for ({})", a.w));
    expect2!(near(b.w, bx.w - 120.0 - handle, 1.0), "and the one that asks for nothing takes the rest");
    expect2!(near(a.x, bx.x, 0.5), "the first pane is at the start");
    expect2!(near(b.x, bx.x + a.w + handle, 1.0), "and the second after the handle");
    expect2!(near(a.h, bx.h, 0.5), "a pane is as tall as the view");
    // The handle sits in the gap between them.
    let split = s.find("#split").item();
    let cx = s.cx();
    let bars = kid(cx, split, 1);
    let grip = kid(cx, bars, 0).map(|g| cx.tree.frame(g));
    expect2!(grip.is_some(), "there is one handle between two panes");
    let Some(grip) = grip else { return };
    expect2!(near(grip.x, bx.x + a.w, 1.0), "the handle is in the gap");
    expect2!(near(grip.w, handle, 0.5), "and is the theme's width");
    // Dragging it gives the first pane room and takes it from the second.
    let y = grip.y + grip.h * 0.5;
    drag(&mut s, grip.x + handle * 0.5, y, grip.x + handle * 0.5 + 60.0, y, 8);
    s.frames(4);
    let (l, r) = (s.rect("#left"), s.rect("#right"));
    expect2!(near(l.w, 180.0, 6.0), format!("dragging the handle resizes the panes ({})", l.w));
    expect2!(near(r.w, bx.w - l.w - handle, 1.5), "and what one takes the other gives up");
    expect2!(near(r.x, bx.x + l.w + handle, 1.5), "and the handle takes the pane with it");
    // And it stops at the first pane's minimum.
    let cx = s.cx();
    let again = kid(cx, bars, 0).map_or(Rect::default(), |g| cx.tree.frame(g));
    let x = again.x + handle * 0.5;
    drag(&mut s, x, y, x - 300.0, y, 8);
    s.frames(4);
    let l = s.rect("#left");
    expect2!(near(l.w, 60.0, 1.0), format!("a pane is never dragged below its minWidth ({})", l.w));
});

rdil_test_main!();
