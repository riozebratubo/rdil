//! A component based on Menu keeps what rdilc does for a Menu: the rows an Instantiator
//! makes in it, and a submenu's row, against screens/menu-based-probe.dil. An app's bar
//! menus lost both when they were given a base of their own (2026-12-23). DIL's case:
//! tests/lang-logic-types/dilc-1028-cases/ok_menu_based.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::menu_based_probe::MenuBasedProbe;
use rdil_ui::generated::NoUp;

type S = Screen<MenuBasedProbe>;

/// The bundled RobotoFlex as the default face, as DIL's drivers set it.
fn screen() -> Option<S> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil"); // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if !face.is_some() {
        return None;
    }
    rdil_render::font::set_default(face, 16.0);
    Some(Screen::with(ScreenOptions { width: 800.0, height: 800.0, scale: 1.0, ..Default::default() }))
}

/// The height the probe's menu `which` opens at.
fn open_height(s: &mut S, which: i32) -> f32 {
    s.call_with(|k, cx, c| k.fn_open_menu(cx, c, &mut NoUp, which));
    s.frames(10);
    let h = rdil_ui::popup::top_frame(s.cx()).h;
    println!("menu {which}: {h:.1} high");
    s.key(rdil_ui::keys::Key_Escape, 0, "");
    s.frames(10);
    h
}

rdil_test!(MenuBased, an_instantiators_rows_are_the_menus, {
    let Some(mut s) = screen() else {
        verify2!(false, "the bundled RobotoFlex face");
        return;
    };
    s.frames(3);
    let plain = open_height(&mut s, 0);
    let used = open_height(&mut s, 1);
    let own = open_height(&mut s, 2);
    // four rows, not the one written: taller than the two-row menu too
    let two = open_height(&mut s, 3);
    compare!(plain > two + 1.0, true);
    compare!((used - plain).abs() < 0.5, true);
    compare!((own - plain).abs() < 0.5, true);
});

rdil_test!(MenuBased, a_submenu_has_its_row, {
    let Some(mut s) = screen() else {
        verify2!(false, "the bundled RobotoFlex face");
        return;
    };
    s.frames(3);
    let plain = open_height(&mut s, 3);
    for which in 4..=6 {
        let h = open_height(&mut s, which);
        compare!((h - plain).abs() < 0.5, true);
    }
});

rdil_test_main!();
