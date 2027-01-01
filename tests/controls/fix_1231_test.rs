//! Controls audit 2026-12-31, carried from DIL, against screens/fix-1231-probe.dil: what a
//! ToolBar gives its children, the menu's icon column, a dialog's least width, a ComboBox in
//! a row given no width and a floating label's own room.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::fix_1231_probe::Fix1231;
use rdil_ui::generated::NoUp;

type S = Screen<Fix1231>;

fn screen() -> S {
    rdil_test_controls::install_font();
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 700.0, scale: 1.0, ..Default::default() });
    s.frames(6);
    s
}

// A Label and a ToolButton take the bar's inks, unless one is written above them.
rdil_test!(Fix1231, a_bars_children_take_its_inks, {
    let s = screen();
    expect!(s.label_ink());
    expect!(s.tool_ink());
    expect!(s.own_ink());
});

// The Labels at the ends keep clear of the edge, on their outer side only.
rdil_test!(Fix1231, a_label_at_a_bars_end_is_inset, {
    let mut s = screen();
    let inset = s.inset().to_string();
    expect_compare!(s.prop("#first", "leftPadding"), inset);
    expect_compare!(s.prop("#last", "rightPadding"), inset);
    let of_middle = s.prop("#middle", "leftPadding");
    expect_compare!(s.prop("#first", "rightPadding"), of_middle);
    expect_compare!(s.prop("#last", "leftPadding"), of_middle);
    expect_compare!(s.prop("#own", "leftPadding"), "3".to_string());
});

// A Button stands at its own height in the middle of the bar, not stretched as tall.
rdil_test!(Fix1231, a_button_does_not_fill_the_bar, {
    let mut s = screen();
    let (bar, save) = (s.rect("#bar"), s.rect("#save"));
    let own = s.rect("#alone").h; // a Button's height outside a bar
    expect2!((save.h - own.min(bar.h)).abs() < 0.6, format!("Save is {} tall, a Button is {own}", save.h));
    expect2!((save.y + save.h * 0.5 - bar.y - bar.h * 0.5).abs() < 1.1, format!("in the middle ({save:?} in {bar:?})"));
});

// Every row of a menu hears whether one has an icon, again as icons come and go; a menu
// with none keeps no room.
rdil_test!(Fix1231, a_menus_rows_share_the_icon_column, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_open_menu(cx, c, &mut NoUp));
    s.frames(20);
    expect!(s.menu_up());
    expect!(s.paste_room());
    expect!(s.copy_room());
    expect!(!s.alone_room());
    s.call_with(|k, cx, c| k.set_paste_icon(cx, c, true));
    s.frames(3);
    expect!(s.paste_room());
});

// A short title over a field that fills: 280 dp at least.
rdil_test!(Fix1231, a_dialog_has_a_least_width, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_open_ask(cx, c, &mut NoUp));
    s.frames(30);
    let w = s.rect("#ask").w;
    expect2!(w >= 279.5, format!("the dialog is {w} wide"));
});

rdil_test!(Fix1231, a_combo_box_in_a_loose_row_keeps_its_width, {
    let mut s = screen();
    let (combo, beside) = (s.rect("#combo"), s.rect("#beside"));
    expect2!(combo.w > 40.0, format!("the box is {} wide", combo.w));
    expect2!(beside.x >= combo.x + combo.w - 0.5, "nothing is drawn over it");
});

// Where the style floats the label above the box, the field is taller by its room; where it
// rides on the outline, or stands inside the box (Material 3), no taller.
rdil_test!(Fix1231, a_floating_label_has_room_of_its_own, {
    let mut s = screen();
    let (plain, labelled) = (s.rect("#plain").h, s.rect("#labelled").h);
    if s.above() {
        expect2!(labelled > plain + 5.0, format!("{labelled} against {plain}"));
    } else {
        expect2!((labelled - plain).abs() < 0.6, format!("{labelled} against {plain}"));
    }
});

rdil_test_main!();
