//! Internationalization (DIL's `dil_i18n`): dTr()/dTranslate() catalogs, the active
//! language and following the system's, %n plural forms, number formatting by language,
//! `Dil.locale(name)`, and the words rdil itself draws (the selection bar's Cut, Copy...).
//!
//! A catalog is a table rdilc compiles from a gettext .po file straight into Rust; the
//! app's generated code registers it at startup. `dTr("Hello")` compiles to
//! `i18n::tr("", "", "Hello", -1)`, and every binding that calls it depends on
//! `version()`, so switching the language dirties every translated string in one frame.
//! With no catalog, `tr` gives the source text back, as dTr does.
//!
//! `current_language()` is "" until something sets it: "" is the untranslated text.

use crate::locale::{self, Data};
use std::sync::RwLock;

/// gettext's small set of plural-count families (a catalog's `Plural-Forms:`), picked by
/// rdilc while compiling a .po.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PluralRule {
    /// nplurals=1: always form 0 (Japanese, Chinese, Korean, Vietnamese, Thai, ...)
    None,
    /// nplurals=2, n==1: form 0, else form 1 (English, German, Dutch, Spanish, ...)
    OneOther,
    /// nplurals=2, n==0 or n==1: form 0, else form 1 (French, Brazilian Portuguese)
    ZeroOneOther,
    /// nplurals=3: n%10==1 && n%100!=11 -> 0; n%10 in 2..4 && n%100 not in 12..14 -> 1; else 2
    Slavic,
    /// the catalog's `plural_fn` decides (one of `plural`'s families)
    Function,
}

/// Which of `rule`'s forms `n` picks, 0-based. A negative count reads as its absolute
/// value.
pub fn plural_index(rule: PluralRule, n: i64) -> usize {
    let n = n.unsigned_abs();
    match rule {
        PluralRule::None => 0,
        PluralRule::ZeroOneOther => usize::from(n > 1),
        PluralRule::Slavic => {
            let (m10, m100) = (n % 10, n % 100);
            if m10 == 1 && m100 != 11 {
                0
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                1
            } else {
                2
            }
        }
        PluralRule::OneOther | PluralRule::Function => usize::from(n != 1),
    }
}

/// The plural families beyond `PluralRule`'s (DIL's `dil_plural_rules.h`), gettext's own
/// formulas over n >= 0. Only those an app's catalogs name are linked.
pub mod plural {
    /// Czech, Slovak
    pub fn czech(n: u64) -> usize {
        if n == 1 {
            0
        } else if (2..=4).contains(&n) {
            1
        } else {
            2
        }
    }
    /// Polish
    pub fn polish(n: u64) -> usize {
        if n == 1 {
            return 0;
        }
        let (m10, m100) = (n % 10, n % 100);
        if (2..=4).contains(&m10) && !(10..20).contains(&m100) { 1 } else { 2 }
    }
    /// Romanian, Moldavian
    pub fn romanian(n: u64) -> usize {
        if n == 1 {
            return 0;
        }
        let m100 = n % 100;
        if n == 0 || (m100 > 0 && m100 < 20) { 1 } else { 2 }
    }
    /// Lithuanian
    pub fn lithuanian(n: u64) -> usize {
        let (m10, m100) = (n % 10, n % 100);
        if m10 == 1 && m100 != 11 {
            0
        } else if m10 >= 2 && !(10..20).contains(&m100) {
            1
        } else {
            2
        }
    }
    /// Latvian
    pub fn latvian(n: u64) -> usize {
        let (m10, m100) = (n % 10, n % 100);
        if m10 == 1 && m100 != 11 {
            0
        } else if n != 0 {
            1
        } else {
            2
        }
    }
    /// Slovenian (4 forms)
    pub fn slovenian(n: u64) -> usize {
        match n % 100 {
            1 => 0,
            2 => 1,
            3 | 4 => 2,
            _ => 3,
        }
    }
    /// Icelandic, Macedonian (2 forms)
    pub fn icelandic(n: u64) -> usize {
        usize::from(n % 10 != 1 || n % 100 == 11)
    }
    /// Irish (5 forms)
    pub fn irish(n: u64) -> usize {
        match n {
            1 => 0,
            2 => 1,
            0..7 => 2,
            7..11 => 3,
            _ => 4,
        }
    }
    /// Arabic (6 forms)
    pub fn arabic(n: u64) -> usize {
        match (n, n % 100) {
            (0, _) => 0,
            (1, _) => 1,
            (2, _) => 2,
            (_, 3..=10) => 3,
            (_, 11..) => 4,
            _ => 5,
        }
    }
}

/// One translated source string, as rdilc compiled it from a .po entry.
#[derive(Debug)]
pub struct CatalogEntry {
    /// dTranslate's context, or dTr's disambiguation; "" for neither
    pub context: &'static str,
    /// the source text, exactly as written in the .dil
    pub msgid: &'static str,
    /// form 0
    pub msgstr: &'static str,
    /// forms 1..nplurals-1 (empty if msgid takes no %n)
    pub plural: &'static [&'static str],
}

#[derive(Debug)]
pub struct Catalog {
    /// "ar", "fr", "pt-BR", ... (whatever the .po is named)
    pub language: &'static str,
    pub rule: PluralRule,
    /// sorted by (context, msgid)
    pub entries: &'static [CatalogEntry],
    /// rule == Function: the form n picks
    pub plural_fn: Option<fn(u64) -> usize>,
}

struct State {
    catalogs: Vec<&'static Catalog>,
    current: String,
    active: Option<&'static Catalog>,
    version: u32,
    follow: bool,
    source: String,
    system: Vec<String>,
    listeners: Vec<fn()>,
    // the active language's locale table, looked up once per switch
    locale_seen: u32,
    locale: Option<&'static Data>,
}

static STATE: RwLock<State> = RwLock::new(State {
    catalogs: Vec::new(),
    current: String::new(),
    active: None,
    // 0 would equal a fresh component's seen_language
    version: 1,
    follow: true,
    source: String::new(),
    system: Vec::new(),
    listeners: Vec::new(),
    locale_seen: 0,
    locale: None,
});

fn read<R>(f: impl FnOnce(&State) -> R) -> R {
    f(&STATE.read().unwrap_or_else(|e| e.into_inner()))
}

fn write<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.write().unwrap_or_else(|e| e.into_inner()))
}

/// Registers a catalog (the app's generated code, at startup). The same language twice
/// replaces the earlier one.
pub fn register_catalog(c: &'static Catalog) {
    write(|s| match s.catalogs.iter_mut().find(|e| e.language == c.language) {
        Some(e) => *e = c,
        None => s.catalogs.push(c),
    });
}

/// "pt_BR.UTF-8" -> "pt-br": tags compared without case and with either separator.
fn norm_tag(t: &str) -> String {
    t.chars().take_while(|c| *c != '.' && *c != '@').map(|c| if c == '_' { '-' } else { c.to_ascii_lowercase() }).collect()
}

fn lang_of(normed: &str) -> &str {
    normed.split('-').next().unwrap_or("")
}

fn apply_language(s: &mut State, code: &str) {
    if code == s.current {
        return;
    }
    s.current = code.into();
    s.active = s.catalogs.iter().find(|c| c.language == code).copied();
    s.version = s.version.wrapping_add(1).max(1);
}

/// Switches the active language ("" clears it) and bumps `version()`; nothing when it is
/// already current. The app chose: the system's language is not followed from here on.
pub fn set_language(code: &str) {
    write(|s| {
        s.follow = false;
        apply_language(s, code);
    });
}

/// The active language, "" for the untranslated text.
pub fn current_language() -> String {
    read(|s| s.current.clone())
}

/// Bumped by every set_language() that changes the language.
pub fn version() -> u32 {
    read(|s| s.version)
}

/// The first of `available` the person's `wanted` list reaches: for each wanted tag in
/// order, the same tag, then a shorter form ("de-ch" -> "de"), then any of the same
/// language ("pt-pt" takes "pt-br"); "" when none.
pub fn best_language(wanted: &[String], available: &[String]) -> String {
    for w0 in wanted {
        let w = norm_tag(w0);
        if w.is_empty() {
            continue;
        }
        if let Some(a) = available.iter().find(|a| norm_tag(a) == w) {
            return a.clone();
        }
        let mut cut = w.clone();
        while let Some(p) = cut.rfind('-') {
            cut.truncate(p);
            if let Some(a) = available.iter().find(|a| norm_tag(a) == cut) {
                return a.clone();
            }
        }
        let lang = lang_of(&w).to_string();
        if let Some(a) = available.iter().find(|a| lang_of(&norm_tag(a)) == lang) {
            return a.clone();
        }
    }
    String::new()
}

/// What the app ships: every catalog's language and every locale table's tag.
pub fn available_languages() -> Vec<String> {
    let mut out: Vec<String> = read(|s| s.catalogs.iter().map(|c| c.language.to_string()).collect());
    for t in locale::tags() {
        if !out.iter().any(|o| norm_tag(o) == norm_tag(t)) {
            out.push(t.into());
        }
    }
    out
}

pub fn set_source_language(tag: &str) {
    write(|s| s.source = tag.into());
}

/// The language the app's own text is written in; "en" unless said.
pub fn source_language() -> String {
    read(|s| if s.source.is_empty() { "en".into() } else { s.source.clone() })
}

/// Picks the best of what the app ships for the system's languages and makes it current.
/// True when something matched. Turns following back on.
pub fn set_language_from_system() -> bool {
    let mut avail = available_languages();
    let (system, source) = write(|s| {
        s.follow = true;
        (s.system.clone(), if s.source.is_empty() { "en".to_string() } else { s.source.clone() })
    });
    if avail.is_empty() {
        return false; // nothing to choose between: an app with no translations is left alone
    }
    avail.push(source.clone());
    let pick = best_language(&system, &avail);
    if pick.is_empty() {
        return false;
    }
    // the source language is the untranslated text, unless a locale table or a catalog
    // was linked for it
    let untranslated = norm_tag(&pick) == norm_tag(&source)
        && locale::find(&pick).is_none()
        && !read(|s| s.catalogs.iter().any(|c| norm_tag(c.language) == norm_tag(&pick)));
    write(|s| apply_language(s, if untranslated { "" } else { &pick }));
    true
}

/// Following the system's language on (the default) or off; on applies it at once.
pub fn set_follow_system(on: bool) {
    write(|s| s.follow = on);
    if on {
        set_language_from_system();
    }
}

pub fn follows_system() -> bool {
    read(|s| s.follow)
}

/// What the host read from the system, most preferred first.
pub fn system_languages() -> Vec<String> {
    read(|s| s.system.clone())
}

/// For hosts: the system's languages, at startup and after every change. Follows them
/// when following, then tells the listeners.
pub fn system_languages_changed(tags: &[String]) {
    let follow = write(|s| {
        s.system = tags.to_vec();
        s.follow
    });
    if follow {
        set_language_from_system();
    }
    for f in read(|s| s.listeners.clone()) {
        f();
    }
}

/// For another translation engine: called after the system's languages change. At most
/// eight.
pub fn add_system_language_listener(f: fn()) {
    write(|s| {
        if !s.listeners.contains(&f) && s.listeners.len() < 8 {
            s.listeners.push(f);
        }
    });
}

/// Whether a language reads right to left (Arabic, Hebrew, Persian, Urdu, Yiddish,
/// Pashto, Sindhi, Dhivehi).
pub fn is_rtl(code: &str) -> bool {
    let b = code.as_bytes();
    b.len() >= 2
        && (b.len() == 2 || matches!(b[2], b'-' | b'_'))
        && ["ar", "he", "fa", "ur", "yi", "ps", "sd", "dv"].iter().any(|p| b[..2].eq_ignore_ascii_case(p.as_bytes()))
}

fn find(cat: &Catalog, context: &str, msgid: &str) -> Option<&'static CatalogEntry> {
    let entries: &'static [CatalogEntry] = cat.entries;
    entries.binary_search_by(|e| (e.context, e.msgid).cmp(&(context, msgid))).ok().map(|i| &entries[i])
}

fn substitute_n(s: &str, n: i64) -> String {
    s.replace("%n", &n.to_string())
}

/// What every dTr()/dTranslate() compiles to: the context first, then the
/// disambiguation, then neither. `n` < 0: no %n, the translation as it is; `n` >= 0
/// picks a plural form and puts `n` in for every `%n`.
pub fn tr(context: &str, disambiguation: &str, source: &str, n: i64) -> String {
    let cat = read(|s| s.active);
    let e = cat.and_then(|cat| {
        (!context.is_empty()).then(|| find(cat, context, source)).flatten()
            .or_else(|| (!disambiguation.is_empty()).then(|| find(cat, disambiguation, source)).flatten())
            .or_else(|| find(cat, "", source))
    });
    if n < 0 {
        return e.map_or_else(|| source.to_string(), |e| e.msgstr.to_string());
    }
    let idx = match (e, cat) {
        (Some(_), Some(c)) => match c.plural_fn {
            Some(f) => f(n.unsigned_abs()),
            None => plural_index(c.rule, n),
        },
        _ => plural_index(PluralRule::OneOther, n),
    };
    let picked = match e {
        None => source,
        Some(e) if idx == 0 || idx > e.plural.len() => e.msgstr,
        Some(e) => e.plural[idx - 1],
    };
    substitute_n(picked, n)
}

// ---- numbers ------------------------------------------------------------------------

fn active_locale() -> Option<&'static Data> {
    let (seen, v, d) = read(|s| (s.locale_seen, s.version, s.locale));
    if seen == v {
        return d;
    }
    let d = locale::find(&current_language());
    write(|s| {
        s.locale = d;
        s.locale_seen = v;
    });
    d
}

/// The languages that write "1.234,5" when no locale table says otherwise.
fn uses_comma_decimal(lang: &str) -> bool {
    const COMMA: [&str; 21] =
        ["fr", "de", "es", "it", "pt", "nl", "pl", "tr", "sv", "fi", "da", "nb", "nn", "cs", "sk", "el", "ro", "uk", "ru", "hu", "id"];
    let b = lang.as_bytes();
    b.len() >= 2 && (b.len() == 2 || matches!(b[2], b'-' | b'_')) && COMMA.iter().any(|p| b[..2].eq_ignore_ascii_case(p.as_bytes()))
}

/// How many binary digits |v| has after the point (its exact decimal expansion has that
/// many digits after the point too, the last a 5).
fn fraction_bits(v: f64) -> i32 {
    if v == 0.0 || !v.is_finite() {
        return 0;
    }
    let bits = v.abs().to_bits();
    let exp = ((bits >> 52) & 0x7FF) as i32;
    let (mut mant, e2) = if exp == 0 { (bits & ((1 << 52) - 1), -1074) } else { ((bits & ((1 << 52) - 1)) | (1 << 52), exp - 1075) };
    // |v| = mant * 2^e2
    let mut k = -e2;
    while k > 0 && mant & 1 == 0 {
        mant >>= 1;
        k -= 1;
    }
    k.max(0)
}

/// |value| with `decimals` after the point, a half rounded up as usual
/// (2.5 -> "3", 0.125 -> "0.13").
fn fixed_digits(value: f64, decimals: i32) -> String {
    let places = decimals.max(0) as usize;
    let mut v = value.abs();
    if fraction_bits(v) == places as i32 + 1 {
        v = v.next_up();
    }
    format!("{v:.places$}")
}

const GROUP_MARK: char = '\u{1D}';

fn put_digits(out: &mut String, ascii: &str, l: Option<&Data>) {
    for c in ascii.chars() {
        match (c, l.and_then(|l| l.digits)) {
            ('0'..='9', Some(d)) => out.push_str(d[(c as u8 - b'0') as usize]),
            _ => out.push(c),
        }
    }
}

fn group_digits(whole: &str, primary: usize, secondary: usize) -> Vec<&str> {
    let mut groups = vec![];
    let mut end = whole.len();
    let mut size = primary;
    while end > 0 {
        let start = end.saturating_sub(size);
        groups.insert(0, &whole[start..end]);
        end = start;
        size = secondary;
    }
    groups
}

fn format_number_locale(value: f64, decimals: i32, l: &Data) -> String {
    let digits = fixed_digits(value, decimals);
    let (whole, frac) = digits.split_once('.').unwrap_or((&digits, ""));
    let primary = l.group_primary as usize;
    let secondary = if l.group_secondary != 0 { l.group_secondary as usize } else { primary };
    let min = if l.min_grouping != 0 { l.min_grouping as usize } else { 1 };
    let groups = if primary == 0 || whole.len() < primary + min { vec![whole] } else { group_digits(whole, primary, secondary) };
    let ascii = groups.join(&GROUP_MARK.to_string());
    let mut out = String::new();
    if value < 0.0 {
        out.push_str(l.minus);
    }
    let mut num = String::new();
    put_digits(&mut num, &ascii, Some(l));
    out.push_str(&num.replace(GROUP_MARK, l.group));
    if !frac.is_empty() {
        out.push_str(l.decimal);
        put_digits(&mut out, frac, Some(l));
    }
    out
}

/// `Number.toLocaleString()` in the active language: `decimals` is rdilc's fact (0 for
/// an int, 2 for a real). A locale table, when one is registered, decides the separators,
/// grouping and digits; without one, "1.234,56" for the comma-decimal languages and
/// "1,234.56" for the rest.
pub fn format_number(value: f64, decimals: i32) -> String {
    if let Some(l) = active_locale() {
        return format_number_locale(value, decimals, l);
    }
    let comma = uses_comma_decimal(&current_language());
    let (dec, grp) = if comma { (',', '.') } else { ('.', ',') };
    let digits = fixed_digits(value, decimals);
    let (whole, frac) = digits.split_once('.').unwrap_or((&digits, ""));
    let mut out = String::new();
    if value < 0.0 {
        out.push('-');
    }
    out.push_str(&group_digits(whole, 3, 3).join(&grp.to_string()));
    if !frac.is_empty() {
        out.push(dec);
        out.push_str(frac);
    }
    out
}

/// The active language's decimal separator: what format_number() writes and what a
/// string's toFloat() reads.
pub fn decimal_separator() -> char {
    if let Some(l) = active_locale() {
        let mut c = l.decimal.chars();
        if let (Some(d), None) = (c.next(), c.next()) {
            return d;
        }
    }
    if uses_comma_decimal(&current_language()) { ',' } else { '.' }
}

// ---- Dil.locale(name) ------------------------------------------------------------------

/// CLDR's likely territory for a language alone: what turns "de" into "de_DE".
const LIKELY: [(&str, &str); 76] = [
    ("af", "ZA"), ("am", "ET"), ("ar", "EG"), ("az", "AZ"), ("be", "BY"), ("bg", "BG"), ("bn", "BD"), ("bs", "BA"),
    ("ca", "ES"), ("cs", "CZ"), ("cy", "GB"), ("da", "DK"), ("de", "DE"), ("el", "GR"), ("en", "US"), ("es", "ES"),
    ("et", "EE"), ("eu", "ES"), ("fa", "IR"), ("fi", "FI"), ("fil", "PH"), ("fr", "FR"), ("ga", "IE"), ("gl", "ES"),
    ("gu", "IN"), ("he", "IL"), ("hi", "IN"), ("hr", "HR"), ("hu", "HU"), ("hy", "AM"), ("id", "ID"), ("is", "IS"),
    ("it", "IT"), ("ja", "JP"), ("ka", "GE"), ("kk", "KZ"), ("km", "KH"), ("kn", "IN"), ("ko", "KR"), ("ky", "KG"),
    ("lo", "LA"), ("lt", "LT"), ("lv", "LV"), ("mk", "MK"), ("ml", "IN"), ("mn", "MN"), ("mr", "IN"), ("ms", "MY"),
    ("my", "MM"), ("nb", "NO"), ("ne", "NP"), ("nl", "NL"), ("nn", "NO"), ("no", "NO"), ("pa", "IN"), ("pl", "PL"),
    ("pt", "BR"), ("ro", "RO"), ("ru", "RU"), ("si", "LK"), ("sk", "SK"), ("sl", "SI"), ("sq", "AL"), ("sr", "RS"),
    ("sv", "SE"), ("sw", "TZ"), ("ta", "IN"), ("te", "IN"), ("th", "TH"), ("tr", "TR"), ("uk", "UA"), ("ur", "PK"),
    ("uz", "UZ"), ("vi", "VN"), ("zh", "CN"), ("zu", "ZA"),
];

fn likely_territory(lang: &str) -> Option<&'static str> {
    LIKELY.iter().find(|l| l.0 == lang).map(|l| l.1)
}

/// What a locale name stands for: its table when one is registered, its language, and
/// whether it is the "C" locale (a name not known).
#[derive(Default)]
struct Loc {
    l: Option<&'static Data>,
    lang: String,
    territory: String,
    c: bool,
}

fn resolve_locale(name_in: &str) -> Loc {
    let name = if name_in.is_empty() { current_language() } else { name_in.to_string() };
    if name.is_empty() || name == "C" || name == "POSIX" {
        return Loc { c: true, ..Loc::default() };
    }
    let head = name.split(['.', '@']).next().unwrap_or("");
    let parts: Vec<&str> = head.split(['_', '-']).collect();
    if parts.is_empty() || parts[0].is_empty() {
        return Loc { c: true, ..Loc::default() };
    }
    let mut out = Loc { lang: parts[0].to_ascii_lowercase(), ..Loc::default() };
    let mut hant = false;
    for p in &parts[1..] {
        if p.len() == 2 || (p.len() == 3 && p.as_bytes()[0].is_ascii_digit()) {
            out.territory = p.to_ascii_uppercase();
        } else if p.len() == 4 && p.eq_ignore_ascii_case("hant") {
            hant = true;
        }
    }
    let mut tag = out.lang.clone();
    if hant {
        tag += "-Hant";
    }
    if !out.territory.is_empty() {
        tag += "-";
        tag += &out.territory;
    }
    out.l = locale::find(&tag);
    // Traditional Chinese with no territory is Taiwan's
    if hant && out.territory.is_empty() {
        out.territory = "TW".into();
    }
    if out.l.is_none() && likely_territory(&out.lang).is_none() {
        out.c = true;
    }
    out
}

fn minus_of(l: &Loc) -> String {
    l.l.filter(|d| !d.minus.is_empty()).map_or("-".into(), |d| d.minus.into())
}

/// CLDR's plus sign is the minus sign with '+' for its dash.
fn plus_of(l: &Loc) -> String {
    minus_of(l).replace(['-', '\u{2212}'], "+")
}

fn decimal_of(l: &Loc) -> String {
    match l.l {
        Some(d) if !d.decimal.is_empty() => d.decimal.into(),
        _ if l.c => ".".into(),
        _ => if uses_comma_decimal(&l.lang) { "," } else { "." }.into(),
    }
}

fn group_of(l: &Loc) -> String {
    match l.l {
        Some(d) if !d.group.is_empty() => d.group.into(),
        _ if l.c => ",".into(),
        _ => if uses_comma_decimal(&l.lang) { "." } else { "," }.into(),
    }
}

/// CLDR's exponential symbol: "E" but for the Arabic and Persian numbering systems.
fn exponential_of(l: &Loc) -> String {
    if l.c {
        return "e".into();
    }
    if l.l.and_then(|d| d.digits).is_some() {
        if l.lang == "ar" {
            return "أس".into();
        }
        if l.lang == "fa" {
            return "×۱۰^".into();
        }
    }
    "E".into()
}

fn digits_of(l: &Loc, ascii: &str) -> String {
    let mut out = String::new();
    put_digits(&mut out, ascii, l.l);
    out
}

fn grouped(l: &Loc, whole: &str) -> String {
    let (mut primary, mut secondary, mut min) = (3, 3, 1);
    if l.c {
        primary = 0;
    } else if let Some(d) = l.l {
        primary = d.group_primary as usize;
        secondary = if d.group_secondary != 0 { d.group_secondary as usize } else { primary };
        min = if d.min_grouping != 0 { d.min_grouping as usize } else { 1 };
    }
    if primary == 0 || whole.len() < primary + min {
        return digits_of(l, whole);
    }
    group_digits(whole, primary, secondary).iter().map(|g| digits_of(l, g)).collect::<Vec<_>>().join(&group_of(l))
}

/// |v| to `sig` significant digits, halves rounded up: the digits and the power of ten of
/// the first.
fn significant(v: f64, sig: i32) -> (String, i32) {
    let sig = sig.max(1) as usize;
    let v = v.abs();
    if v == 0.0 {
        return ("0".repeat(sig), 0);
    }
    // the exact expansion, far enough to see whether the rest is a half
    let s = format!("{v:.70e}");
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let mut exp10: i32 = e.parse().unwrap_or(0);
    let all: Vec<u8> = m.bytes().filter(u8::is_ascii_digit).collect();
    let mut digits: Vec<u8> = all.iter().take(sig).copied().collect();
    while digits.len() < sig {
        digits.push(b'0');
    }
    if sig < all.len() && all[sig] >= b'5' {
        let mut i = sig as i32 - 1;
        while i >= 0 && digits[i as usize] == b'9' {
            digits[i as usize] = b'0';
            i -= 1;
        }
        if i >= 0 {
            digits[i as usize] += 1;
        } else {
            digits.insert(0, b'1');
            digits.pop();
            exp10 += 1;
        }
    }
    (String::from_utf8(digits).unwrap_or_default(), exp10)
}

fn exponent_form(l: &Loc, negative: bool, digits: &str, exp10: i32, upper: bool, trim: bool) -> String {
    let mut frac = &digits[1..];
    if trim {
        frac = frac.trim_end_matches('0');
    }
    let mut out = if negative { minus_of(l) } else { String::new() };
    out += &digits_of(l, &digits[..1]);
    if !frac.is_empty() {
        out += &decimal_of(l);
        out += &digits_of(l, frac);
    }
    let x: String = exponential_of(l).chars().map(|c| if upper { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() }).collect();
    out += &x;
    out += &if exp10 < 0 { minus_of(l) } else { plus_of(l) };
    out += &digits_of(l, &format!("{:02}", exp10.unsigned_abs()));
    out
}

fn fixed_form(l: &Loc, value: f64, decimals: i32, trim: bool) -> String {
    let d = fixed_digits(value, decimals);
    let (whole, mut frac) = d.split_once('.').unwrap_or((&d, ""));
    if trim {
        frac = frac.trim_end_matches('0');
    }
    let mut out = if value < 0.0 { minus_of(l) } else { String::new() };
    out += &grouped(l, whole);
    if !frac.is_empty() {
        out += &decimal_of(l);
        out += &digits_of(l, frac);
    }
    out
}

/// The name a locale stands for: a language alone takes its usual territory ("de" ->
/// "de_DE"); a name not known is "C"; "" is the active language.
pub fn dil_locale_name(name: &str) -> String {
    let l = resolve_locale(name);
    if l.c {
        return "C".into();
    }
    let t = if !l.territory.is_empty() { Some(l.territory.as_str()) } else { likely_territory(&l.lang) };
    match t {
        Some(t) => format!("{}_{t}", l.lang),
        None => l.lang,
    }
}

/// Number.toLocaleString(locale, format, precision), as written for the locale:
/// "f" fixed, "e"/"E" exponent, "g"/"G" the shorter (trailing zeros dropped); halves
/// rounded up; the locale's grouping, digits and signs.
pub fn format_number_as(value: f64, locale: &str, format: &str, precision: i32) -> String {
    let l = resolve_locale(locale);
    let f = format.chars().next().unwrap_or('f');
    let p = if precision < 0 { 6 } else { precision };
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value < 0.0 { minus_of(&l) + "inf" } else { "inf".into() };
    }
    match f {
        'e' | 'E' => {
            let (digits, exp10) = significant(value, p + 1);
            exponent_form(&l, value < 0.0, &digits, exp10, f == 'E', false)
        }
        'g' | 'G' => {
            let sig = if p == 0 { 1 } else { p };
            let (digits, exp10) = significant(value, sig);
            if exp10 < -4 || exp10 >= sig {
                exponent_form(&l, value < 0.0, &digits, exp10, f == 'G', true)
            } else {
                fixed_form(&l, value, sig - 1 - exp10, true)
            }
        }
        _ => fixed_form(&l, value, p, false),
    }
}

/// A number written as `locale` writes it, read back (Number.fromLocaleString); NaN for
/// text that is no number.
pub fn parse_number_as(locale: &str, text: &str) -> f64 {
    let l = resolve_locale(locale);
    let (decimal, group, minus, plus) = (decimal_of(&l), group_of(&l), minus_of(&l), plus_of(&l));
    let exp = exponential_of(&l);
    let text = text.trim_matches([' ', '\t']);
    let mut ascii = String::new();
    let mut rest = text;
    'outer: while !rest.is_empty() {
        if minus != "-" && rest.starts_with(&minus) {
            ascii.push('-');
            rest = &rest[minus.len()..];
            continue;
        }
        if plus != "+" && rest.starts_with(&plus) {
            ascii.push('+');
            rest = &rest[plus.len()..];
            continue;
        }
        if rest.starts_with(&decimal) {
            ascii.push('.');
            rest = &rest[decimal.len()..];
            continue;
        }
        if group != decimal && rest.starts_with(&group) {
            rest = &rest[group.len()..];
            continue;
        }
        if let Some(d) = l.l.and_then(|d| d.digits) {
            for (k, nd) in d.iter().enumerate() {
                if rest.starts_with(nd) {
                    ascii.push((b'0' + k as u8) as char);
                    rest = &rest[nd.len()..];
                    continue 'outer;
                }
            }
        }
        if exp.len() > 1 && rest.starts_with(&exp) {
            ascii.push('e');
            rest = &rest[exp.len()..];
            continue;
        }
        let c = rest.chars().next().unwrap();
        if c.is_ascii_digit() || matches!(c, '-' | '+' | 'e' | 'E') {
            ascii.push(c);
            rest = &rest[1..];
            continue;
        }
        return f64::NAN;
    }
    if ascii.is_empty() {
        return f64::NAN;
    }
    rdil_sys::parse_f64(&ascii).unwrap_or(f64::NAN)
}

/// A Locale's properties (Locale.decimalPoint and the rest).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LocaleField {
    DecimalPoint,
    GroupSeparator,
    Percent,
    ZeroDigit,
    Exponential,
    AmText,
    PmText,
    /// 0 Sunday .. 6
    FirstDayOfWeek,
    /// Dil.LeftToRight 0, Dil.RightToLeft 1
    TextDirection,
}

pub fn locale_text(locale: &str, field: LocaleField) -> String {
    let l = resolve_locale(locale);
    let pick = |f: fn(&Data) -> &'static str, dflt: &str| l.l.map(f).filter(|s| !s.is_empty()).unwrap_or(dflt).to_string();
    match field {
        LocaleField::DecimalPoint => decimal_of(&l),
        LocaleField::GroupSeparator => group_of(&l),
        LocaleField::Percent => pick(|d| d.percent, "%"),
        LocaleField::ZeroDigit => l.l.and_then(|d| d.digits).map_or("0".into(), |d| d[0].into()),
        LocaleField::Exponential => exponential_of(&l),
        LocaleField::AmText => pick(|d| d.am, "AM"),
        LocaleField::PmText => pick(|d| d.pm, "PM"),
        _ => locale_int(locale, field).to_string(),
    }
}

pub fn locale_int(locale: &str, field: LocaleField) -> i32 {
    let l = resolve_locale(locale);
    match field {
        LocaleField::FirstDayOfWeek => match l.l {
            Some(d) => d.first_day as i32,
            // without a table: Sunday where CLDR starts the week on it, else Monday
            None if l.c => 1,
            None if ["en", "ja", "ko", "zh", "pt", "he", "hi", "th"].contains(&l.lang.as_str()) => 0,
            None if ["ar", "fa"].contains(&l.lang.as_str()) => 6,
            None => 1,
        },
        LocaleField::TextDirection => i32::from(!l.c && is_rtl(&l.lang)),
        _ => 0,
    }
}

// ---- the words rdil itself draws -------------------------------------------------------

/// The text selection bar's words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FrameworkString {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

const ENGLISH: [&str; 4] = ["Cut", "Copy", "Paste", "Select all"];

/// In every language rdil ships locale tables for, worded as Android's own selection
/// toolbar words them.
const ROWS: [(&str, [&str; 4]); 48] = [
    ("ar", ["قص", "نسخ", "لصق", "تحديد الكل"]),
    ("bg", ["Изрязване", "Копиране", "Поставяне", "Избиране на всички"]),
    ("bn", ["কাটুন", "কপি করুন", "পেস্ট করুন", "সব বেছে নিন"]),
    ("ca", ["Retalla", "Copia", "Enganxa", "Selecciona-ho tot"]),
    ("cs", ["Vyjmout", "Kopírovat", "Vložit", "Vybrat vše"]),
    ("da", ["Klip", "Kopiér", "Indsæt", "Vælg alle"]),
    ("de", ["Ausschneiden", "Kopieren", "Einfügen", "Alle auswählen"]),
    ("el", ["Αποκοπή", "Αντιγραφή", "Επικόλληση", "Επιλογή όλων"]),
    ("es", ["Cortar", "Copiar", "Pegar", "Seleccionar todo"]),
    ("et", ["Lõika", "Kopeeri", "Kleebi", "Vali kõik"]),
    ("fa", ["برش", "کپی", "جای‌گذاری", "انتخاب همه"]),
    ("fi", ["Leikkaa", "Kopioi", "Liitä", "Valitse kaikki"]),
    ("fil", ["I-cut", "Kopyahin", "I-paste", "Piliin lahat"]),
    ("fr", ["Couper", "Copier", "Coller", "Tout sélectionner"]),
    ("he", ["גזירה", "העתקה", "הדבקה", "בחירת הכול"]),
    ("hi", ["काटें", "कॉपी करें", "चिपकाएं", "सभी को चुनें"]),
    ("hr", ["Izreži", "Kopiraj", "Zalijepi", "Odaberi sve"]),
    ("hu", ["Kivágás", "Másolás", "Beillesztés", "Összes kijelölése"]),
    ("id", ["Potong", "Salin", "Tempel", "Pilih semua"]),
    ("it", ["Taglia", "Copia", "Incolla", "Seleziona tutto"]),
    ("ja", ["切り取り", "コピー", "貼り付け", "すべて選択"]),
    ("ko", ["잘라내기", "복사", "붙여넣기", "모두 선택"]),
    ("lt", ["Iškirpti", "Kopijuoti", "Įklijuoti", "Pasirinkti viską"]),
    ("lv", ["Izgriezt", "Kopēt", "Ielīmēt", "Atlasīt visu"]),
    ("mr", ["कट करा", "कॉपी करा", "पेस्ट करा", "सर्व निवडा"]),
    ("ms", ["Potong", "Salin", "Tampal", "Pilih semua"]),
    ("nb", ["Klipp ut", "Kopiér", "Lim inn", "Velg alle"]),
    ("ne", ["काट्नुहोस्", "प्रतिलिपि गर्नुहोस्", "टाँस्नुहोस्", "सबै छान्नुहोस्"]),
    ("nl", ["Knippen", "Kopiëren", "Plakken", "Alles selecteren"]),
    ("pl", ["Wytnij", "Kopiuj", "Wklej", "Zaznacz wszystko"]),
    ("pt-PT", ["Cortar", "Copiar", "Colar", "Selecionar tudo"]),
    ("pt", ["Recortar", "Copiar", "Colar", "Selecionar tudo"]),
    ("ro", ["Decupați", "Copiați", "Inserați", "Selectați tot"]),
    ("ru", ["Вырезать", "Копировать", "Вставить", "Выбрать все"]),
    ("sk", ["Vystrihnúť", "Kopírovať", "Prilepiť", "Vybrať všetko"]),
    ("sl", ["Izreži", "Kopiraj", "Prilepi", "Izberi vse"]),
    ("sr", ["Исеци", "Копирај", "Налепи", "Изабери све"]),
    ("sv", ["Klipp ut", "Kopiera", "Klistra in", "Markera alla"]),
    ("sw", ["Kata", "Nakili", "Bandika", "Chagua zote"]),
    ("ta", ["வெட்டு", "நகலெடு", "ஒட்டு", "அனைத்தையும் தேர்ந்தெடு"]),
    ("te", ["కత్తిరించు", "కాపీ చేయి", "అతికించు", "అన్నీ ఎంచుకోండి"]),
    ("th", ["ตัด", "คัดลอก", "วาง", "เลือกทั้งหมด"]),
    ("tr", ["Kes", "Kopyala", "Yapıştır", "Tümünü seç"]),
    ("uk", ["Вирізати", "Копіювати", "Вставити", "Вибрати все"]),
    ("ur", ["کٹ کریں", "کاپی کریں", "پیسٹ کریں", "سبھی منتخب کریں"]),
    ("vi", ["Cắt", "Sao chép", "Dán", "Chọn tất cả"]),
    ("zh-Hant", ["剪下", "複製", "貼上", "全選"]),
    ("zh", ["剪切", "复制", "粘贴", "全选"]),
];

fn row_for(tag: &str) -> Option<&'static [&'static str; 4]> {
    if tag.is_empty() {
        return None;
    }
    let mut t = tag.replace('_', "-");
    let starts = |t: &str, p: &str| t.starts_with(p) && (t.len() == p.len() || t.as_bytes()[p.len()] == b'-');
    if starts(&t, "zh") && ["Hant", "TW", "HK", "MO"].iter().any(|s| t.contains(s)) {
        t = "zh-Hant".into();
    }
    if starts(&t, "pt") && t.contains("PT") {
        t = "pt-PT".into();
    }
    if starts(&t, "nn") || starts(&t, "no") {
        t = "nb".into();
    }
    if starts(&t, "tl") {
        t = "fil".into();
    }
    ROWS.iter().find(|r| starts(&t, r.0)).map(|r| &r.1)
}

/// The word for `which`: the app's own translation first (dTranslate("DIL", "Cut")),
/// then this table's for the active language, then English.
pub fn framework_string(which: FrameworkString) -> String {
    let english = ENGLISH[which as usize];
    let app = tr("DIL", "", english, -1);
    if app != english {
        return app;
    }
    row_for(&current_language()).map_or(english.into(), |r| r[which as usize].into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_families() {
        assert_eq!(plural_index(PluralRule::OneOther, 1), 0);
        assert_eq!(plural_index(PluralRule::OneOther, 0), 1);
        assert_eq!(plural_index(PluralRule::ZeroOneOther, 0), 0);
        assert_eq!(plural_index(PluralRule::Slavic, 21), 0);
        assert_eq!(plural_index(PluralRule::Slavic, 23), 1);
        assert_eq!(plural_index(PluralRule::Slavic, 13), 2);
        assert_eq!(plural::polish(22), 1);
        assert_eq!(plural::polish(12), 2);
    }

    #[test]
    fn best_language_matches() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(best_language(&s(&["de-CH"]), &s(&["fr", "de"])), "de");
        assert_eq!(best_language(&s(&["pt-PT"]), &s(&["pt-BR"])), "pt-BR");
        assert_eq!(best_language(&s(&["ja", "fr_FR.UTF-8"]), &s(&["fr"])), "fr");
        assert_eq!(best_language(&s(&["ja"]), &s(&["fr"])), "");
    }

    #[test]
    fn fixed_digits_round_half_up() {
        assert_eq!(fixed_digits(2.5, 0), "3");
        assert_eq!(fixed_digits(0.125, 2), "0.13");
        assert_eq!(fixed_digits(1e21, 0), "1000000000000000000000");
        assert_eq!(fixed_digits(1.005, 2), "1.00", "1.005 is below the half as a double");
    }

    #[test]
    fn rtl_and_numbers_without_tables() {
        assert!(is_rtl("ar-EG") && is_rtl("he") && !is_rtl("en") && !is_rtl("a"));
        assert_eq!(format_number_as(1234.5, "C", "f", 2), "1234.50");
        assert_eq!(format_number_as(0.000123, "C", "g", 3), "0.000123");
        assert_eq!(format_number_as(1234567.0, "C", "e", 2), "1.23e+06");
        assert_eq!(parse_number_as("C", "1.5e3"), 1500.0);
        assert_eq!(dil_locale_name("de"), "de_DE");
        assert_eq!(dil_locale_name("xx"), "C");
    }
}
