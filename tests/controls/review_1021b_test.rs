//! Controls review PASS 19 (2026-10-21), a second look the same day: DIL's
//! tests/regress/controls-1021b/controls_1021b_dtest.cpp against
//! screens/controls-1021b-probe.dil. The screen-reader cases need the accessibility build
//! (`--features a11y`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1021b_probe::{ControlsProbe1021b, ControlsProbe1021bFix, ControlsProbe1021bMenu};
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Component, Ctx, Cx};

fn opts() -> ScreenOptions {
    ScreenOptions { width: 420.0, height: 700.0, scale: 1.0, dt: 1.0 / 60.0, ..Default::default() }
}

fn screen<T: Component>() -> Screen<T> {
    let mut s: Screen<T> = Screen::with_setup(opts(), rdil_test_controls::style::dil_init_modules);
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call<T: Component>(s: &mut Screen<T>, f: fn(&mut T, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

/// The text the SpinBox's own field shows (the first text input under it).
fn field_text<T: Component>(s: &mut Screen<T>, sel: &str) -> String {
    let Some(it) = s.find(sel).item() else { return String::new() };
    let cx = s.cx();
    let mut stack = vec![it];
    while let Some(i) = stack.pop() {
        if let Some(t) = cx.tree.text_input(i) {
            return t.text().to_string();
        }
        stack.extend(cx.tree.get(i).map_or(&[][..], |n| n.kids()).iter().rev().copied());
    }
    String::new()
}

type P = ControlsProbe1021b;

/// The caret to the field's end: End on a PC; ⌘→ on the Mac, where End scrolls the view
/// as in a Cocoa field (textinput.rs's Mac keys; R12).
fn to_line_end(s: &mut Screen<P>) {
    if rdil_ui::keys::HOST_IS_MAC {
        s.key(Key_Right, ControlModifier, "");
    } else {
        s.key(Key_End, 0, "");
    }
}

// "5" in a 10..99 box, then Return: clamped into the range, and the field shows the value.
rdil_test!(ControlsPass19, spin_box_out_of_range_typed_is_clamped_on_return, {
    let mut s = screen::<P>();
    s.tap("#spa");
    to_line_end(&mut s);
    s.key(Key_Backspace, 0, "");
    s.key(Key_Backspace, 0, "");
    s.type_text("5");
    s.key(Key_Return, 0, "");
    s.frames(3);
    let shown = field_text(&mut s, "#spa");
    expect2!(s.spa_value() == 10, format!("typed \"5\" into SpinBox {{ from: 10; to: 99 }} and Return: value {}; want 10 (clamped)", s.spa_value()));
    expect2!(shown == s.spa_value().to_string(), format!("...the field shows \"{shown}\" while the value is {}", s.spa_value()));
});

// A field emptied and left goes back to the value.
rdil_test!(ControlsPass19, spin_box_cleared_field_goes_back_on_focus_loss, {
    let mut s = screen::<P>();
    s.tap("#spa");
    to_line_end(&mut s);
    s.key(Key_Backspace, 0, "");
    s.key(Key_Backspace, 0, "");
    call(&mut s, |k, cx, c, up| k.fn_focus_other(cx, c, up));
    s.frames(3);
    let shown = field_text(&mut s, "#spa");
    expect2!(shown == "50", format!("a cleared field left for another shows \"{shown}\"; the value is {}", s.spa_value()));
});

// DelayButton::checkStateSet: a button checked from outside is drawn full.
rdil_test!(ControlsPass19, delay_button_checked_from_outside_is_full, {
    let mut s = screen::<P>();
    call(&mut s, |k, cx, c, up| k.fn_dly_check(cx, c, up));
    s.advance(500);
    expect2!((s.dly_progress() - 1.0).abs() < 0.001, format!("DelayButton checked from outside: progress {}; want 1", s.dly_progress()));
});

#[cfg(feature = "a11y")]
mod spoken {
    use super::*;
    use rdil_ui::a11y::{self, A11yTree, Change, Node};
    use rdil_ui::popup::overlay::a11y_layers;
    use rdil_ui::ItemId;

    fn rebuild<T: Component>(s: &mut Screen<T>, t: &mut A11yTree) -> (bool, Change) {
        let root = s.root();
        let cx = s.cx();
        let layers = a11y_layers(cx, root);
        t.rebuild(&mut cx.tree, root, &layers)
    }

    fn nodes<T: Component>(s: &mut Screen<T>) -> Vec<Node> {
        let root = s.root();
        let cx = s.cx();
        let layers = a11y_layers(cx, root);
        a11y::tree(&cx.tree, root, &layers)
    }

    fn node_of(v: &[Node], it: Option<ItemId>) -> Option<&Node> {
        v.iter().find(|n| Some(n.item) == it)
    }

    // The same text twice in a row: each toast is said.
    rdil_test!(ControlsPass19, repeated_toast_text_is_announced_again, {
        let mut s = screen::<P>();
        let mut t = A11yTree::default();
        rebuild(&mut s, &mut t);
        call(&mut s, |k, cx, c, up| k.fn_tm_twice(cx, c, up));
        let mut said = 0;
        for _ in (0..6000).step_by(50) {
            s.advance(50);
            // each saying counts: the two can land in one change ("Saved. Saved")
            said += rebuild(&mut s, &mut t).1.announce.matches("Saved").count();
        }
        expect2!(said == 2, format!("two toasts \"Saved\" were announced {said} times; want 2"));
    });

    // ProgressBar says a percentage; BusyIndicator is said while it runs.
    rdil_test!(ControlsPass19Fixes, indicators_speak, {
        let mut s: Screen<Fix> = Screen::with(opts());
        s.frames(10); // a running BusyIndicator never settles
        let v = nodes(&mut s);
        let pb = node_of(&v, s.find("#pb").item());
        expect2!(pb.is_some_and(|n| n.description == "42%"), format!("ProgressBar 0.42 says \"{}\"", pb.map_or("(no node)", |n| n.description.as_str())));
        let busy = node_of(&v, s.find("#busy").item());
        expect2!(busy.is_some_and(|n| n.role == a11y::Role::ProgressBar), "a running BusyIndicator is a ProgressBar node");
        call(&mut s, |k, cx, c, up| k.fn_busy_stop(cx, c, up));
        let v = nodes(&mut s);
        expect2!(node_of(&v, s.find("#busy").item()).is_none(), "a stopped BusyIndicator is not in the tree");
    });

    // A slider is adjustable, not clickable, and an adjust steps it; a Tumbler steps to the
    // next item, an editable SpinBox up one, the TimePicker's hour.
    rdil_test!(ControlsPass19Fixes, adjust_steps_sliders, {
        let mut s: Screen<Fix> = Screen::with(opts());
        s.frames(10);
        let v = nodes(&mut s);
        let sl = node_of(&v, s.find("#sl").item());
        expect2!(sl.is_some_and(|n| n.adjustable && !n.clickable), "a Slider node is adjustable and not clickable");
        let mut adjust = |s: &mut Screen<Fix>, sel: &str, dir: i32| {
            let Some(it) = s.find(sel).item() else { return false };
            let root = s.root();
            let mut took = false;
            s.call_with(|k, cx, c| {
                let layers = a11y_layers(cx, root);
                let mut d = |cx: &mut Cx, f, a: &mut rdil_ui::Args| k.dil_fire_out(cx, c, f, a, &mut NoUp);
                took = a11y::adjust_item(cx, &mut d, c, root, &layers, it, dir);
            });
            took
        };
        let took1 = adjust(&mut s, "#sl", 1);
        expect2!(took1 && (s.sl_value() - 6.0).abs() < 0.001, format!("adjust +1 on a Slider at 5 gave {}{}", s.sl_value(), if took1 { "" } else { " (no key taken)" }));
        expect2!(adjust(&mut s, "#sl", -1) && (s.sl_value() - 5.0).abs() < 0.001, format!("adjust -1 gave {}", s.sl_value()));
        expect2!(adjust(&mut s, "#tu", 1) && s.tu_index() == 4, format!("adjust +1 on a Tumbler at 3 gave {}", s.tu_index()));
        expect2!(adjust(&mut s, "#sb", 1) && s.sb_value() == 51, format!("adjust +1 on an editable SpinBox at 50 gave {}", s.sb_value()));
        expect2!(adjust(&mut s, "#tpk", 1) && s.tpk_hour() == 8, format!("adjust +1 on a TimePicker at 7:30 gave hour {}", s.tpk_hour()));
    });
}

// ---- the fixes' own checks (2026-10-21) ---------------------------------------------

type Fix = ControlsProbe1021bFix;
type Menu = ControlsProbe1021bMenu;

// the nextCheckState with tristate: (state + 1) % 3; a partial box without tristate goes
// to Checked.
rdil_test!(ControlsPass19Fixes, check_box_tristate, {
    let mut s: Screen<Fix> = Screen::with(opts());
    s.frames(10); // a running BusyIndicator never settles
    let mut seen = [-1; 3];
    for v in &mut seen {
        s.tap("#tri");
        s.frames(3);
        *v = s.tri_state();
    }
    expect2!(seen == [1, 2, 0], format!("tristate clicks went {seen:?}; want 1, 2, 0"));
    expect2!(!s.tri_checked(), "...and ends unchecked");
    expect2!(s.part_state() == 1 && !s.part_checked(), format!("checkState: Dil.PartiallyChecked declared gives state {}, checked {}", s.part_state(), s.part_checked()));
    s.tap("#part");
    s.frames(3);
    expect2!(s.part_state() == 2 && s.part_checked(), format!("a click on a partial box without tristate gives state {}, checked {}; want Checked", s.part_state(), s.part_checked()));
    s.tap("#cdl");
    s.frames(3);
    expect2!(s.cdl_state() == 1, format!("a tristate CheckDelegate's first click gives state {}", s.cdl_state()));
});

// A key a control leaves alone reaches what holds it.
rdil_test!(ControlsPass19Fixes, keys_a_control_leaves_alone_pass_on, {
    let mut s: Screen<Fix> = Screen::with(opts());
    s.frames(10);
    call(&mut s, |k, cx, c, up| k.fn_hs_focus(cx, c, up));
    s.key(Key_Up, 0, "");
    s.frames(2);
    expect2!(s.caught() == 1, format!("Up on a horizontal Slider reached its parent {} times", s.caught()));
    call(&mut s, |k, cx, c, up| k.fn_sbl_focus(cx, c, up));
    s.key(Key_Up, 0, "");
    s.frames(2);
    expect2!(s.caught() == 2, format!("Up on a SpinBox at its top reached its parent (count {})", s.caught()));
    call(&mut s, |k, cx, c, up| k.fn_cb_focus(cx, c, up));
    s.key(Key_Escape, 0, "");
    s.frames(2);
    expect2!(s.caught() == 12, format!("Escape on a closed ComboBox reached its parent (count {})", s.caught()));
});

// Menu keys: Home, End; Right opens a submenu on its first row; Left brings the menu back.
rdil_test!(ControlsPass19Fixes, menu_keys, {
    let mut s = screen::<Menu>();
    call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    expect2!(s.menu_open(), "the menu opened");
    s.key(Key_End, 0, "");
    s.frames(2);
    expect2!(s.menu_index() == 3, format!("End highlights row {}; want 3 (Last)", s.menu_index()));
    s.key(Key_Home, 0, "");
    s.frames(2);
    expect2!(s.menu_index() == 0, format!("Home highlights row {}; want 0", s.menu_index()));
    s.key(Key_Down, 0, "");
    s.key(Key_Down, 0, "");
    s.frames(2);
    expect2!(s.menu_index() == 2, format!("two Downs reach the submenu row ({})", s.menu_index()));
    s.key(Key_Right, 0, "");
    s.frames(5);
    // A cascading (desktop) menu keeps itself open beside its submenu; one that does not
    // (a phone's) swaps the submenu into its place.
    if s.menu_cascade() {
        expect2!(s.sub_open() && s.menu_open(), "Right opened the submenu beside the menu (cascade)");
    } else {
        expect2!(s.sub_open() && !s.menu_open(), "Right opened the submenu in the menu's place");
    }
    expect2!(s.sub_index() == 0, format!("...on its first row ({})", s.sub_index()));
    s.key(Key_Left, 0, "");
    s.frames(5);
    expect2!(!s.sub_open() && s.menu_open(), "Left closed the submenu, the menu open");
    expect2!(s.menu_index() == 2, format!("...on the submenu's row ({})", s.menu_index()));
    s.key(Key_Left, 0, "");
    s.frames(3);
    expect2!(s.menu_open(), "Left in a top-level menu leaves it open");
});

// On Windows, WinLayout: the affirmative button first. On the Mac, MacLayout:
// Cancel, then Ok (dialog.dil's dil_dialog_order; R12).
rdil_test!(ControlsPass19Fixes, dialog_buttons_in_platform_order, {
    let mut s = screen::<Menu>();
    call(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_read_order(cx, c, up));
    if rdil_ui::keys::HOST_IS_MAC {
        expect2!(s.dlg_first() == 0x40_0000 && s.dlg_second() == 0x400, format!("the right-hand buttons are {}, {}; want Cancel (4194304) then Ok (1024)", s.dlg_first(), s.dlg_second()));
        expect2!(!s.dlg_accept_first(), "the Mac puts the affirmative button last");
        return;
    }
    expect2!(s.dlg_first() == 0x400 && s.dlg_second() == 0x40_0000, format!("the right-hand buttons are {}, {}; want Ok (1024) then Cancel (4194304)", s.dlg_first(), s.dlg_second()));
    expect2!(s.dlg_accept_first(), "acceptText's button comes first on Windows too");
});

rdil_test_main!();
