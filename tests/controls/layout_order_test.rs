//! A box layout's children in the order the app wants (DIL's BoxLayout::order_fn, rdil's
//! Tree::set_order_fn; DIL's tests/controls-core/layout_order_1121_probe_dtest.cpp),
//! against screens/layout-order-1121-probe.dil (rdil's copy, its bodies in Rust).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::layout_order_1121_probe::LayoutOrder1121;
use rdil_ui::generated::NoUp;
use rdil_ui::{Ctx, Cx};

type L = LayoutOrder1121;

fn screen() -> Screen<L> {
    Screen::with(ScreenOptions { width: 400.0, height: 100.0, scale: 1.0, ..Default::default() })
}

/// What a native function of the screen says, with the frame's context.
fn ask(s: &mut Screen<L>, f: fn(&mut L, &mut Cx, &Ctx, &mut NoUp) -> f64) -> f64 {
    let mut v = 0.0;
    s.call_with(|k, cx, c| v = f(k, cx, c, &mut NoUp));
    v
}

fn ax(s: &mut Screen<L>) -> f64 {
    ask(s, |k, cx, c, up| k.fn_ax(cx, c, up))
}
fn bx(s: &mut Screen<L>) -> f64 {
    ask(s, |k, cx, c, up| k.fn_bx(cx, c, up))
}
fn ccx(s: &mut Screen<L>) -> f64 {
    ask(s, |k, cx, c, up| k.fn_ccx(cx, c, up))
}

// Written order, then the order the hook gives: c, the repeated two, b, a.
rdil_test!(LayoutOrder1121, hook_orders_the_children, {
    let mut s = screen();
    s.frames(2);
    expect!(ax(&mut s) < bx(&mut s));
    expect!(bx(&mut s) < ccx(&mut s));
    s.call_with(|k, cx, c| k.fn_reverse(cx, c, &mut NoUp));
    s.frames(2);
    expect_compare!(ccx(&mut s), 0.0);
    expect_compare!(bx(&mut s), 40.0); // c 30 + two 5s
    expect_compare!(ax(&mut s), 60.0);
});

// The Repeater's model changes: the children are built again in the written order, and
// the hook puts them back in its own.
rdil_test!(LayoutOrder1121, hook_runs_again_after_a_repeater_rebuilds, {
    let mut s = screen();
    s.frames(2);
    s.call_with(|k, cx, c| k.fn_reverse(cx, c, &mut NoUp));
    s.frames(2);
    s.call_with(|k, cx, c| k.set_n(cx, c, 3));
    s.frames(3);
    let mut kids = 0;
    s.call_with(|k, cx, c| kids = k.fn_kids(cx, c, &mut NoUp));
    expect_compare!(kids, 6);
    expect_compare!(ccx(&mut s), 0.0);
    expect_compare!(bx(&mut s), 45.0); // c 30 + three 5s
    expect_compare!(ax(&mut s), 65.0);
});

// Without a hook a rebuild is the written order, as always.
rdil_test!(LayoutOrder1121, no_hook_is_the_written_order, {
    let mut s = screen();
    s.frames(2);
    s.call_with(|k, cx, c| k.set_n(cx, c, 1));
    s.frames(3);
    expect_compare!(ax(&mut s), 0.0);
    expect_compare!(bx(&mut s), 10.0);
    expect_compare!(ccx(&mut s), 35.0);
});

rdil_test_main!();
