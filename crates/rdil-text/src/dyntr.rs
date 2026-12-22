//! Dynamic (app-owned) string tables (DIL's `dil::dyntr`): a runtime translator for text
//! the app supplies itself as Rust tables rather than through rdilc's `dTr`/.po catalogs
//! (`i18n`). A separate module on purpose: the two share no state and no language code,
//! and an app can use either, both (one for its own strings, one for a vendored control
//! library's), or neither.
//!
//! Why not `i18n`: its catalogs come from `.po` files compiled by rdilc, keyed by the
//! source string plus context, and an unknown language clears to the source text. An
//! app-owned table keys purely on the source string, is filled by hand (or by a script over
//! the app's own translation sheet, as an app's and another app's are), and treats an
//! unrecognized language code as a no-op: a stray value from a settings row or a system
//! locale must never blank a UI that was already showing a known language.
//!
//! Like DIL's, a Translator lives on the frame thread: the system-language listener every
//! Translator shares walks the ones made on its thread.

use crate::i18n;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

/// English key -> translated string. An empty table is a legitimate registration (the
/// app's own source language): `t`/`ts` fall back to the key when a table has no entry.
pub type Table = BTreeMap<String, String>;

/// A table from pairs: `table(&[("Save", "Salvar")])`.
pub fn table(pairs: &[(&str, &str)]) -> Table {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

type Hook = Box<dyn FnMut()>;

struct Inner {
    follow: bool,
    tables: Vec<Table>,
    /// lower-cased code -> index into tables (sorted: a stable pick whatever the order of
    /// registration)
    languages: BTreeMap<String, usize>,
    current_language: String,
    current_table: Option<usize>,
    revision: u32,
    hook: Option<Hook>,
}

thread_local! {
    /// Every live Translator of this thread, for the one listener they share.
    #[allow(clippy::missing_const_for_thread_local)] // a false positive on Android: it is const
    static LIVE: RefCell<Vec<Weak<RefCell<Inner>>>> = const { RefCell::new(Vec::new()) };
}

fn on_system_languages() {
    // Over a copy, each found again: follow_system_now() runs the app's handler, which may
    // make or destroy a Translator (a destroyed one no longer upgrades).
    let now: Vec<Weak<RefCell<Inner>>> = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        l.retain(|w| w.strong_count() > 0);
        l.clone()
    });
    for w in now {
        if let Some(inner) = w.upgrade() {
            follow_system_now(&inner);
        }
    }
}

fn follow_system_now(inner: &Rc<RefCell<Inner>>) {
    let pick = {
        let s = inner.borrow();
        if !s.follow || s.languages.is_empty() {
            return;
        }
        let mut avail: Vec<String> = s.languages.keys().cloned().collect();
        // the source text's language counts as available: English for an English speaker
        // even when only other tables are registered
        let source = i18n::source_language().to_ascii_lowercase();
        if !source.is_empty() && !s.languages.contains_key(&source) {
            avail.push(source);
            avail.sort();
        }
        let pick = i18n::best_language(&i18n::system_languages(), &avail);
        if pick.is_empty() {
            return;
        }
        let table = s.languages.get(&pick).copied();
        (pick, table)
    };
    activate(inner, pick.0, pick.1);
}

/// Makes `lang` active and tells the hook, outside any borrow (the hook may use this
/// Translator, or drop another).
fn activate(inner: &Rc<RefCell<Inner>>, lang: String, table: Option<usize>) {
    let hook = {
        let mut s = inner.borrow_mut();
        if lang == s.current_language && table == s.current_table {
            return;
        }
        s.current_language = lang;
        s.current_table = table;
        s.revision = s.revision.wrapping_add(1);
        s.hook.take()
    };
    if let Some(mut h) = hook {
        h();
        let mut s = inner.borrow_mut();
        if s.hook.is_none() {
            s.hook = Some(h); // unless the hook put a new one in its place
        }
    }
}

/// One app's set of languages and the active one. Not a singleton: an app wraps one in
/// its own global if it wants process-wide access; a test makes its own.
pub struct Translator {
    inner: Rc<RefCell<Inner>>,
}

impl Default for Translator {
    fn default() -> Self {
        Translator::new()
    }
}

impl Translator {
    /// Follows the system's language by default, as `i18n` does: the best of its
    /// registered languages for the person's list (`i18n::system_languages`), picked again
    /// when languages are registered and when the list changes. `set_active_language` is
    /// the app (or the person, through the app's own setting) choosing, and ends that.
    pub fn new() -> Translator {
        let inner = Rc::new(RefCell::new(Inner {
            follow: true,
            tables: Vec::new(),
            languages: BTreeMap::new(),
            current_language: String::new(),
            current_table: None,
            revision: 0,
            hook: None,
        }));
        LIVE.with(|l| l.borrow_mut().push(Rc::downgrade(&inner)));
        i18n::add_system_language_listener(on_system_languages);
        Translator { inner }
    }

    pub fn set_follow_system(&self, on: bool) {
        self.inner.borrow_mut().follow = on;
        if on {
            follow_system_now(&self.inner);
        }
    }

    pub fn follows_system(&self) -> bool {
        self.inner.borrow().follow
    }

    /// Adds a table, returning its index for `register_language` (a bare code and a
    /// region-qualified one, "fr" and "fr_FR", selecting the same table).
    pub fn add_table(&self, table: Table) -> usize {
        let mut s = self.inner.borrow_mut();
        s.tables.push(table);
        s.tables.len() - 1
    }

    /// Registers `code` (lower-cased) against a table already added. Registering a code
    /// again replaces its mapping.
    pub fn register_language(&self, code: &str, table_index: usize) {
        self.inner.borrow_mut().languages.insert(code.to_ascii_lowercase(), table_index);
        follow_system_now(&self.inner);
    }

    /// Adds `table` and registers `code` against it.
    pub fn register_language_table(&self, code: &str, table: Table) {
        let i = self.add_table(table);
        self.register_language(code, i);
    }

    /// Registers every code in `codes` against one new table.
    pub fn register_languages(&self, codes: &[&str], table: Table) {
        let i = self.add_table(table);
        for c in codes {
            self.register_language(c, i);
        }
    }

    /// Switches the active language (case-insensitive). An unregistered code is ignored,
    /// and so is the language already active: both leave `revision` and the hook alone.
    /// Either way the app has chosen: the system's language is no longer followed.
    pub fn set_active_language(&self, code: &str) {
        let lang = code.to_ascii_lowercase();
        let table = {
            let mut s = self.inner.borrow_mut();
            let Some(&t) = s.languages.get(&lang) else { return }; // unknown code: no-op
            s.follow = false; // the app chose
            t
        };
        activate(&self.inner, lang, Some(table));
    }

    /// The system's language changed (or a language was registered): follow it, if
    /// following.
    pub fn follow_system_now(&self) {
        follow_system_now(&self.inner);
    }

    /// The active code as it was set, lower-cased; empty before any.
    pub fn active_language(&self) -> String {
        self.inner.borrow().current_language.clone()
    }

    /// `source` in the active table, or `source` itself (the English text) when there is
    /// no active table or no entry for it.
    pub fn t(&self, source: &str) -> String {
        let s = self.inner.borrow();
        s.current_table
            .and_then(|i| s.tables.get(i))
            .and_then(|t| t.get(source))
            .map_or_else(|| source.to_string(), Clone::clone)
    }

    /// `t` then one pass of %1/%2/%3 substitution: a parameter that itself holds "%2" is
    /// never scanned again. A marker with no argument given is "".
    pub fn ts(&self, source: &str, p1: &str, p2: &str, p3: &str) -> String {
        let resolved = self.t(source);
        let params = [p1, p2, p3];
        let mut out = String::with_capacity(resolved.len() + p1.len() + p2.len() + p3.len());
        let mut rest = resolved.as_str();
        while let Some(i) = rest.find('%') {
            out += &rest[..i];
            match rest.as_bytes().get(i + 1) {
                Some(&d @ b'1'..=b'3') => {
                    out += params[(d - b'1') as usize];
                    rest = &rest[i + 2..];
                }
                _ => {
                    out.push('%');
                    rest = &rest[i + 1..];
                }
            }
        }
        out += rest;
        out
    }

    /// Bumped by every actual language change: the dynamic-table analogue of
    /// `i18n::version`, for a `Tr` global's `revision` property.
    pub fn revision(&self) -> u32 {
        self.inner.borrow().revision
    }

    /// Runs after an actual language change, once `active_language` and `revision`
    /// already reflect it.
    pub fn set_language_changed_hook(&self, hook: impl FnMut() + 'static) {
        self.inner.borrow_mut().hook = Some(Box::new(hook));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_and_substitution() {
        let t = Translator::new();
        t.set_follow_system(false);
        t.register_languages(&["pt_br", "pt"], table(&[("Save %1", "Salvar %1"), ("Hi", "Oi")]));
        t.register_language_table("de", Table::new());
        assert_eq!(t.t("Hi"), "Hi");
        t.set_active_language("PT_BR");
        assert_eq!((t.t("Hi"), t.active_language(), t.revision()), ("Oi".into(), "pt_br".into(), 1));
        t.set_active_language("xx");
        t.set_active_language("pt_br");
        assert_eq!(t.revision(), 1);
        assert_eq!(t.ts("Save %1", "%2 file", "x", ""), "Salvar %2 file");
        assert_eq!(t.ts("100% %3%", "a", "", ""), "100% %");
        t.set_active_language("de");
        assert_eq!(t.t("Hi"), "Hi");
    }
}
