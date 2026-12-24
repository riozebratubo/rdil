//! A StackView's page follows its stack when the window is resized, in the frame the
//! resize is drawn in (an app's shell: the pages beside a rail in a SplitView, with
//! transitions of the stack's own), against screens/stack-resize-probe.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::stack_resize_probe::StackResizeProbe;

type S = Screen<StackResizeProbe>;

/// The stack's width, its page's, and the least of what the page holds; the headline
/// centred in the page counts as that width when it is in the middle and as 0 when not.
fn widths(s: &mut S) -> (f32, f32, f32) {
    let (stack, mid) = (s.rect("#stack"), s.rect("#first/dest/empty/headline"));
    let centred = ((mid.x + mid.w * 0.5) - (stack.x + stack.w * 0.5)).abs() <= 1.0;
    let held = s.rect("#first/dest").w.min(s.rect("#first/dest/inner").w).min(s.rect("#first/dest/empty").w).min(if centred { stack.w } else { 0.0 });
    (stack.w, s.rect("#first").w, held)
}

rdil_test!(StackResize, a_page_follows_its_stack_when_the_window_is_resized, {
    rdil_test_controls::install_font();
    let mut s: S = Screen::with(ScreenOptions { width: 600.0, height: 400.0, scale: 1.0, dt: 0.016, start: 0.0 });
    s.frames(30);
    let (stack, page, inner) = widths(&mut s);
    expect2!(stack > 400.0 && page == stack && inner == stack, format!("at 600: the stack {stack}, its page {page}, what fills the page {inner}"));

    for width in [800.0f32, 500.0, 900.0, 600.0] {
        s.set_size(width, 400.0);
        // what a host draws for a resize: a frame, and those it is asked for after it. (The
        // panes are shared out again by a handler that hears their box's new width, which
        // the frame's layout gives it: without a frame asked for after that, the stack
        // and its page kept the width of before -- an app's pages, 2026-12-23.)
        s.settle(8);
        let (stack, page, inner) = widths(&mut s);
        // (the rail is 100 wide and the handle 8)
        expect2!(stack == width - 108.0 && page == stack && inner == stack, format!("resized to {width}, once no frame is asked for: the stack {stack} (of {}), its page {page}, the least of what the page holds {inner}", width - 108.0));
        s.frames(5);
        let (stack, page, inner) = widths(&mut s);
        expect2!(page == stack && inner == stack, format!("resized to {width}, frames later: the stack {stack}, its page {page}, the least of what the page holds {inner}"));
    }
});

rdil_test_main!();
