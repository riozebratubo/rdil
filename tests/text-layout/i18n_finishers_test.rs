//! DIL's tests/text-layout/i18n_finishers_dtest.cpp: i18n_finishers.dil driven headless,
//! with the Swedish and Turkish tailorings linked (build.rs: `locales`).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-text-layout/i18n_finishers_test

use rdil_test::screen::Screen;
use rdil_test::*;
use rdil_test_text_layout::i18n_finishers::I18nFinishers;
use rdil_ui::generated::i18n;
use rdil_ui::reflect::Value;

type S = Screen<I18nFinishers>;

fn ask<R: Default>(s: &mut S, f: impl FnOnce(&mut I18nFinishers, &mut rdil_ui::Cx, &rdil_ui::Ctx) -> R) -> R {
    let mut r = R::default();
    s.call_with(|k, cx, c| r = f(k, cx, c));
    r
}

/// A screen as a host makes one: the app's start-up (dil_init_modules: the tailorings
/// its `locales` link) run first.
fn screen() -> S {
    Screen::with_setup(Default::default(), rdil_test_text_layout::dil_init_modules)
}

fn order(s: &mut S) -> String {
    ask(s, |k, cx, c| k.fn_order(cx, c))
}

rdil_test!(I18nFinishers, a_model_sorted_by_the_language, {
    i18n::set_language("sv");
    let mut s = screen();
    s.frames(2);
    compare!(order(&mut s), "apa zebra ål ära öl ".to_string());
    // German puts å, ä and ö with their base letters: the rows sort again.
    i18n::set_language("de");
    s.frames(2);
    compare!(order(&mut s), "ål apa ära öl zebra ".to_string()); // å is a: "al" < "apa"
    // Without sortLocaleAware: code points ("z" < "ä" < "å").
    s.set_prop("#root", "aware", Value::Bool(false));
    s.frames(2);
    compare!(order(&mut s), "apa zebra ära ål öl ".to_string());
    i18n::set_language("");
});

rdil_test!(I18nFinishers, localeCompare_from_a_dil, {
    let mut s = screen();
    s.frames(1);
    i18n::set_language("sv");
    verify!(ask(&mut s, |k, cx, c| k.fn_cmp(cx, c, "ä".into(), "z".into())) > 0); // Swedish: ä after z
    verify!(ask(&mut s, |k, cx, c| k.fn_cmp_in(cx, c, "ä".into(), "z".into(), "de".into())) < 0); // German: ä with a
    verify!(ask(&mut s, |k, cx, c| k.fn_cmp(cx, c, "a".into(), "B".into())) < 0); // not code points
    verify!(ask(&mut s, |k, cx, c| k.fn_cmp_numeric(cx, c, "item 2".into(), "item 10".into())) < 0);
    verify!(ask(&mut s, |k, cx, c| k.fn_cmp(cx, c, "item 2".into(), "item 10".into())) > 0);
    i18n::set_language("");
});

rdil_test!(I18nFinishers, normalize_and_language_case, {
    let mut s = screen();
    s.frames(1);
    compare!(ask(&mut s, |k, cx, c| k.fn_nfd(cx, c, "é".into())), "e\u{301}".to_string());
    compare!(ask(&mut s, |k, cx, c| k.fn_nfc(cx, c, "e\u{301}".into())), "é".to_string());
    compare!(ask(&mut s, |k, cx, c| k.fn_up(cx, c, "istanbul".into())), "ISTANBUL".to_string());
    compare!(ask(&mut s, |k, cx, c| k.fn_up_in(cx, c, "istanbul".into(), "tr".into())), "İSTANBUL".to_string());
    i18n::set_language("tr");
    compare!(ask(&mut s, |k, cx, c| k.fn_up(cx, c, "istanbul".into())), "İSTANBUL".to_string());
    compare!(ask(&mut s, |k, cx, c| k.fn_low(cx, c, "ISTANBUL".into())), "ıstanbul".to_string());
    i18n::set_language("");
});

// TRANSLATIONS (rdilc's build glue): the catalog compiled from i18n/pt_BR.po, registered
// at start, answering once the language is Brazilian Portuguese.
rdil_test!(Translations, a_catalog_from_the_build, {
    use rdil_test_text_layout::translations::Translations;
    let mut s: Screen<Translations> = Screen::with_setup(Default::default(), rdil_test_text_layout::dil_init_modules);
    s.frames(1);
    let said = |s: &mut Screen<Translations>| {
        let mut r = (String::new(), String::new(), String::new(), String::new());
        s.call_with(|k, cx, c| r = (k.fn_hello(cx, c), k.fn_menu(cx, c), k.fn_files(cx, c, 1), k.fn_files(cx, c, 3)));
        r
    };
    compare!(said(&mut s), ("Hello".to_string(), "Open".to_string(), "1 file(s)".to_string(), "3 file(s)".to_string()));
    verify!(i18n::available_languages().iter().any(|l| l == "pt_BR"));
    i18n::set_language("pt_BR");
    s.frames(2);
    compare!(said(&mut s), ("Olá".to_string(), "Abrir".to_string(), "1 arquivo".to_string(), "3 arquivos".to_string()));
    // the Text bound to dTr follows the language
    compare!(s.text("#label"), "Olá".to_string());
    i18n::set_language("");
    s.frames(2);
    compare!(s.text("#label"), "Hello".to_string());
});

rdil_test_main!();
