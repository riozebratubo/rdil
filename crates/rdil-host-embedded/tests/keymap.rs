//! What the keyboard layouts type (DIL's tools/embedded/keymap_test.cpp, the same cases):
//! with no keyboard and no Linux. Keys are evdev numbers: 16 is the Q of a US board, 30 its
//! A, 2 its 1.

use rdil_host_embedded::{KeyTyper, Keymap};

/// (key, shift, altgr)
type Press = (u16, bool, bool);

fn typed(t: &mut KeyTyper, keys: &[Press]) -> String {
    keys.iter().map(|&(code, shift, altgr)| t.type_key(code, shift, altgr)).collect()
}

fn typer(name: &str) -> KeyTyper {
    KeyTyper::new(Keymap::named(name).expect("a built-in layout"))
}

const P: (bool, bool) = (false, false);
fn k(code: u16) -> Press {
    (code, P.0, P.1)
}
fn s(code: u16) -> Press {
    (code, true, false)
}
fn g(code: u16) -> Press {
    (code, false, true)
}

#[test]
fn us() {
    let mut t = typer("us");
    assert_eq!(typed(&mut t, &[k(35), k(18), k(38), k(38), k(24)]), "hello");
    assert_eq!(typed(&mut t, &[s(2), s(30), s(53)]), "!A?");
    assert_eq!(typed(&mut t, &[k(57)]), " ");
    t.caps = true;
    assert_eq!(typed(&mut t, &[k(30), s(30), k(2)]), "Aa1");
}

#[test]
fn german() {
    let mut t = typer("de");
    assert_eq!(typed(&mut t, &[k(21), k(44)]), "zy");
    assert_eq!(typed(&mut t, &[k(39), k(40), k(26), k(12)]), "öäüß");
    assert_eq!(typed(&mut t, &[g(16), g(18), g(8)]), "@€{");
    assert_eq!(typed(&mut t, &[k(41), k(18)]), "ê");
    t.caps = true;
    assert_eq!(typed(&mut t, &[k(39)]), "Ö");
}

#[test]
fn french() {
    let mut t = typer("fr");
    assert_eq!(typed(&mut t, &[k(16), k(17), k(18), k(30)]), "azeq");
    assert_eq!(typed(&mut t, &[k(2), s(2), k(3)]), "&1é");
    assert_eq!(typed(&mut t, &[s(26), k(18)]), "ë");
}

#[test]
fn spanish() {
    let mut t = typer("es");
    assert_eq!(typed(&mut t, &[k(39), g(3)]), "ñ@");
    assert_eq!(typed(&mut t, &[k(40), k(30), k(40), s(18)]), "áÉ");
}

#[test]
fn brazilian() {
    let mut t = typer("br");
    assert_eq!(typed(&mut t, &[k(39), s(39)]), "çÇ");
    assert_eq!(typed(&mut t, &[k(40), k(30), k(26), k(30)]), "ãá");
    assert_eq!(typed(&mut t, &[k(40), k(57)]), "~", "a dead key, then a space");
    assert_eq!(typed(&mut t, &[k(26), k(26)]), "´", "a dead key twice");
    assert_eq!(typed(&mut t, &[k(40), k(45)]), "~x", "a dead key, then a letter it has no form with");
    assert_eq!(typed(&mut t, &[k(89), s(89)]), "/?", "ABNT2's extra key");
}

#[test]
fn the_others() {
    assert_eq!(typed(&mut typer("pt"), &[k(39), k(43), k(24)]), "çõ");
    assert_eq!(typed(&mut typer("gb"), &[s(4), k(43)]), "£#");
    assert_eq!(typed(&mut typer("it"), &[k(26), k(39), k(40)]), "èòà");
}

#[test]
fn a_locale_and_a_file() {
    assert_eq!(Keymap::for_locale("pt_BR.UTF-8"), Keymap::named("br"));
    assert_eq!(Keymap::for_locale("de_DE"), Keymap::named("de"));
    assert_eq!(Keymap::for_locale("C"), None);
    // the US layout with Y and Z swapped, and a dead key on `
    let map = Keymap::parse("# a test\n21 z Z\n44 y Y U+00A5\n41 dead:U+0300 ~\n").expect("a layout");
    let mut t = KeyTyper::new(map);
    assert_eq!(typed(&mut t, &[k(21), s(44), g(44), k(41), k(30), k(16)]), "zY¥àq");
    assert!(Keymap::parse("999 a\n").is_err());
}
