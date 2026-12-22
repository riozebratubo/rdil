// Following the system's language: the port of DIL's tests/text-layout/i18n_system_dtest.cpp
// (dyntr included). A program of its own, as DIL's is: no locale table is
// registered here, so only the catalogs below are "shipped".
//
//   cargo test -p rdil-text --test i18n_system

use rdil_test::*;
use rdil_text::dyntr::{Translator, table};
use rdil_text::i18n::{self, Catalog, CatalogEntry, PluralRule};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// ---- following the system's language (i18n_system_dtest.cpp) -------------------------------

static DE: [CatalogEntry; 1] = [CatalogEntry { context: "", msgid: "Hello", msgstr: "Hallo", plural: &[] }];
static PT: [CatalogEntry; 1] = [CatalogEntry { context: "", msgid: "Hello", msgstr: "Olá", plural: &[] }];
static CAT_DE: Catalog = Catalog { language: "de", rule: PluralRule::OneOther, entries: &DE, plural_fn: None };
static CAT_PT: Catalog = Catalog { language: "pt_BR", rule: PluralRule::OneOther, entries: &PT, plural_fn: None };

fn catalogs() {
    i18n::register_catalog(&CAT_DE);
    i18n::register_catalog(&CAT_PT);
}

fn hello() -> String {
    i18n::tr("", "", "Hello", -1)
}

fn tags(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

rdil_test!(i18n_system, best_match_rules, {
    let avail = tags(&["de", "pt_BR", "fr-CA"]);
    compare!(i18n::best_language(&tags(&["pt-BR"]), &avail), "pt_BR");
    compare!(i18n::best_language(&tags(&["de-CH"]), &avail), "de");
    compare!(i18n::best_language(&tags(&["pt-PT"]), &avail), "pt_BR");
    compare!(i18n::best_language(&tags(&["fr"]), &avail), "fr-CA");
    compare!(i18n::best_language(&tags(&["ja", "de-AT"]), &avail), "de");
    compare!(i18n::best_language(&tags(&["ja"]), &avail), "");
    compare!(i18n::best_language(&tags(&["pt_BR.UTF-8@x"]), &avail), "pt_BR");
});

rdil_test!(i18n_system, follows_then_the_app_chooses, {
    catalogs();
    i18n::set_follow_system(true);
    i18n::system_languages_changed(&tags(&["pt-PT", "en-US"]));
    compare!(i18n::current_language(), "pt_BR");
    compare!(hello(), "Olá");
    // English first: the source text, though "de" and "pt" are shipped
    let v = i18n::version();
    i18n::system_languages_changed(&tags(&["en-GB", "de"]));
    compare!(i18n::current_language(), "");
    compare!(hello(), "Hello");
    verify!(i18n::version() != v);
    i18n::system_languages_changed(&tags(&["ja", "de-CH"]));
    compare!(hello(), "Hallo");
    // the app chose: a later change is not followed
    i18n::set_language("pt_BR");
    verify!(!i18n::follows_system());
    i18n::system_languages_changed(&tags(&["de"]));
    compare!(hello(), "Olá");
    // ...until it asks to follow again
    i18n::set_follow_system(true);
    compare!(hello(), "Hallo");
});

rdil_test!(i18n_system, the_source_language_is_settable, {
    catalogs();
    i18n::set_follow_system(true);
    i18n::set_source_language("de");
    i18n::system_languages_changed(&tags(&["de-DE", "pt-BR"]));
    compare!(hello(), "Hallo");
    i18n::set_source_language("en");
});

rdil_test!(i18n_system, dyntr_follows_too, {
    i18n::set_follow_system(true);
    i18n::system_languages_changed(&tags(&["pt-BR", "en"]));
    let t = Translator::new();
    t.register_languages(&["pt_br"], table(&[("Save", "Salvar")]));
    t.register_languages(&["fr"], table(&[("Save", "Enregistrer")]));
    // registered after the list arrived: picked at registration
    compare!(t.t("Save"), "Salvar");

    i18n::system_languages_changed(&tags(&["fr-FR"]));
    compare!(t.t("Save"), "Enregistrer");

    // English, which the app wrote its keys in and registered no table for
    i18n::system_languages_changed(&tags(&["en-US", "fr"]));
    compare!(t.t("Save"), "Save");

    // the app's own setting wins from then on
    t.set_active_language("pt_br");
    i18n::system_languages_changed(&tags(&["fr"]));
    compare!(t.t("Save"), "Salvar");
    verify!(!t.follows_system());
});

// A Translator whose language-changed hook destroys the last one made: the system's change
// still reaches the one between, and the gone one not at all (DIL review 2026-11-03e: the
// listener walked a list the hook changed, and called freed memory).
rdil_test!(i18n_system, dyntr_handler_destroying_a_translator, {
    i18n::set_follow_system(true);
    i18n::system_languages_changed(&tags(&["pt-BR"]));
    let first = Translator::new();
    let middle = Translator::new();
    let last = Rc::new(RefCell::new(Some(Translator::new())));
    let middle_told = Rc::new(Cell::new(0));
    for t in [&first, &middle, last.borrow().as_ref().unwrap()] {
        t.register_languages(&["pt_br"], table(&[("Save", "Salvar")]));
        t.register_languages(&["fr"], table(&[("Save", "Enregistrer")]));
    }
    let l = last.clone();
    first.set_language_changed_hook(move || {
        l.borrow_mut().take();
    });
    let told = middle_told.clone();
    middle.set_language_changed_hook(move || told.set(told.get() + 1));

    i18n::system_languages_changed(&tags(&["fr-FR"]));
    verify!(last.borrow().is_none());
    compare!(middle_told.get(), 1);
    compare!(middle.t("Save"), "Enregistrer");
});

rdil_test!(i18n_system, nothing_shipped_nothing_changes, {
    catalogs();
    i18n::set_follow_system(true);
    i18n::system_languages_changed(&tags(&["de"]));
    i18n::system_languages_changed(&tags(&["ja", "ko"]));
    compare!(hello(), "Hallo");
});

rdil_test_main!();
