//! A Dialog given a height of its own: `dlg.height` reads that height, not what the content
//! measures to (an app's add-library dialog, 2026-10-18) -- DIL's
//! an app's suite, against screens/dialog-size-probe.dil.
//! FAILS without the overlay case in rdilc's size_as_property() (sema/elements.rs): the
//! ScrollView sized from it came out as tall as everything it held. The second case FAILS
//! without the popup branch of `Ref::BoundSize` in rdilc's emit/mod.rs (the fitted frame).
//! docs/debugging/DEBUGGING_A_LAYOUT_BUG.md, step 9.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::dialog_size_probe::DialogSizeProbe;
use rdil_ui::generated::NoUp;

type S = Screen<DialogSizeProbe>;

fn screen(dlg_height: f64) -> S {
    rdil_test_controls::install_font();
    let mut s: S = Screen::with(ScreenOptions { width: 800.0, height: 400.0, scale: 1.0, ..Default::default() });
    s.call_with(|k, cx, c| k.set_dlg_height(cx, c, dlg_height));
    s.call_with(|k, cx, c| k.fn_show(cx, c, &mut NoUp));
    expect2!(s.settle(2000), "the screen settles");
    s.frames(10);
    s
}

/// A length of the dialog's, in dp (= px at scale 1).
fn dlg(s: &mut S, name: &str) -> f32 {
    s.prop("#addLibrary", name).parse().unwrap_or(f32::NAN)
}

/// What the dialog leaves its content: the height less the title, the buttons and the
/// paddings.
fn room(s: &mut S, height: f32) -> f32 {
    height - dlg(s, "implicitHeaderHeight") - dlg(s, "implicitFooterHeight") - dlg(s, "topPadding") - dlg(s, "padding")
}

rdil_test!(DialogSize, scroll_view_sized_from_the_dialog_height, {
    let mut s = screen(300.0);
    let h = s.rect("#sv").h;
    // 300 less the title, the buttons and the paddings -- nowhere near the 12 rows (~670)
    // it holds.
    let want = room(&mut s, 300.0);
    verify2!(want > 50.0, format!("the dialog leaves its content some room ({want})"));
    expect2!((h - want).abs() < 0.5, format!("the ScrollView is the room the dialog leaves it (h {h}, want {want})"));
    s.frames(10);
    let again = s.rect("#sv").h;
    expect2!((again - h).abs() < 0.5, format!("and stays so (h {again})"));
});

// Given more than the screen has (the room above a keyboard is the case on a phone), the
// popup is fitted to the screen, and `dlg.height` is the height it was fitted to: the
// ScrollView ends above the buttons.
rdil_test!(DialogSize, fitted_dialog_keeps_the_buttons_clear, {
    let mut s = screen(600.0);
    let bx = s.rect("#addLibrary");
    let sv = s.rect("#sv");
    expect2!(bx.h < 400.5, format!("the dialog is fitted to the 400 dp screen (h {})", bx.h));
    let footer_top = bx.y + bx.h - dlg(&mut s, "implicitFooterHeight");
    expect2!(sv.y + sv.h <= footer_top + 0.5, format!("the ScrollView ends above the buttons (bottom {}, buttons at {footer_top})", sv.y + sv.h));
});

rdil_test_main!();
