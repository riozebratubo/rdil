//! i18n_finishers.dil (DIL's own), with the Swedish and Turkish tailorings linked as DIL's
//! `LOCALES sv tr` links them; translations.dil against i18n/pt_BR.po (TRANSLATIONS).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["i18n_finishers.dil", "translations.dil"], &rdilc::build::Options { hooks: true, locales: vec!["sv".into(), "tr".into()], translations: vec!["i18n/pt_BR.po".into()], ..Default::default() });
}
