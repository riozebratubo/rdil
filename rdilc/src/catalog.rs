//! `--compile-catalog` (dil_main.cpp's parse_po, PluralExpr and write_catalog): a
//! translated .po into a module, `<lang>.catalog.rs`, holding the
//! `rdil_text::i18n::Catalog` and a `register()` the app calls when it starts.
//!
//! The .po is read as bytes, as dilc reads it; bytes that are no UTF-8 are replaced as the
//! text is written (D32).

use rdil_text::i18n::plural;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

#[derive(Clone, Debug, Default)]
struct PoEntry {
    context: Vec<u8>,
    msgid: Vec<u8>,
    msgid_plural: Vec<u8>,
    msgstr: Vec<Vec<u8>>,
    /// `#, fuzzy`: msgmerge's guess, not a translation
    fuzzy: bool,
    /// where its msgid is, for a duplicate's message
    line: usize,
}

/// C's escapes, as gettext writes and reads them.
fn po_unescape(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let hex = |c: u8| (c as char).to_digit(16);
    let mut i = 0;
    while i < s.len() {
        if s[i] != b'\\' || i + 1 >= s.len() {
            out.push(s[i]);
            i += 1;
            continue;
        }
        i += 1;
        let c = s[i];
        i += 1;
        match c {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'v' => out.push(11),
            b'x' => {
                let mut v = 0;
                let from = i;
                while i < s.len() && i < from + 2 && let Some(d) = hex(s[i]) {
                    v = v * 16 + d;
                    i += 1;
                }
                if i == from {
                    out.extend_from_slice(b"\\x"); // no digit: kept as written
                } else {
                    out.push(v as u8);
                }
            }
            b'0'..=b'7' => {
                let mut v = 0u32;
                let from = i - 1;
                i = from;
                while i < s.len() && i < from + 3 && (b'0'..=b'7').contains(&s[i]) {
                    v = v * 8 + u32::from(s[i] - b'0');
                    i += 1;
                }
                out.push((v & 0xFF) as u8);
            }
            other => out.push(other), // `"`, `'`, `?`, `\`, and the unknown
        }
    }
    out
}

/// One "..." literal, from the first quote in `rest`, unescaped.
fn read_po_quoted(rest: &[u8]) -> Vec<u8> {
    let Some(open) = rest.iter().position(|&c| c == b'"') else { return Vec::new() };
    let mut body = Vec::new();
    let mut i = open + 1;
    while i < rest.len() && rest[i] != b'"' {
        if rest[i] == b'\\' && i + 1 < rest.len() {
            body.push(rest[i]);
            i += 1;
        }
        body.push(rest[i]);
        i += 1;
    }
    po_unescape(&body)
}

/// C's atoi: white space, a sign, digits.
fn atoi(s: &[u8]) -> i64 {
    let s = s.trim_ascii_start();
    let negative = s.first() == Some(&b'-');
    let digits = s.iter().skip(usize::from(matches!(s.first(), Some(b'+' | b'-')))).take_while(|c| c.is_ascii_digit());
    let v = digits.fold(0i64, |v, &c| v.saturating_mul(10).saturating_add(i64::from(c - b'0')));
    if negative { -v } else { v }
}

/// Entries with msgctxt, msgid, msgid_plural and msgstr[N], each continued by bare "..."
/// lines. gettext needs no blank line between entries: a msgctxt, a msgid or a comment
/// after a msgstr starts the next one.
fn parse_po(src: &[u8], path: &str) -> Vec<PoEntry> {
    #[derive(Clone, Copy, PartialEq)]
    enum Active {
        Nothing,
        Context,
        Id,
        Plural,
        Str(usize),
    }
    struct State {
        out: Vec<PoEntry>,
        cur: PoEntry,
        have: bool,
        active: Active,
        /// a `#, fuzzy` read before the entry's keywords
        fuzzy: bool,
    }
    impl State {
        fn flush(&mut self) {
            let done = std::mem::take(&mut self.cur);
            if self.have {
                self.out.push(done);
            }
            self.have = false;
            self.active = Active::Nothing;
        }
        fn begin(&mut self) {
            if matches!(self.active, Active::Str(_)) {
                self.flush();
            }
            self.take_fuzzy();
        }
        fn take_fuzzy(&mut self) {
            self.cur.fuzzy |= std::mem::take(&mut self.fuzzy);
        }
    }
    let mut s = State { out: Vec::new(), cur: PoEntry::default(), have: false, active: Active::Nothing, fuzzy: false };
    // `w`, then the end, a blank or '['
    let word = |t: &[u8], w: &str| t.starts_with(w.as_bytes()) && t.get(w.len()).is_none_or(|&c| matches!(c, b' ' | b'\t' | b'['));

    for (n, line) in src.split(|&c| c == b'\n').enumerate() {
        let lineno = n + 1;
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let Some(start) = line.iter().position(|&c| c != b' ' && c != b'\t') else {
            s.flush();
            s.fuzzy = false;
            continue;
        };
        let t = &line[start..];
        if t[0] == b'#' {
            // a comment after a msgstr belongs to the next entry
            if matches!(s.active, Active::Str(_)) {
                s.flush();
            }
            if t.get(1) == Some(&b',') && t[2..].split(|&c| matches!(c, b',' | b' ' | b'\t')).any(|f| f == b"fuzzy") {
                s.fuzzy = true;
            }
            continue;
        }
        if word(t, "msgctxt") {
            s.begin();
            s.have = true;
            s.cur.context = read_po_quoted(&t[7..]);
            s.active = Active::Context;
        } else if word(t, "msgid_plural") {
            s.have = true;
            s.cur.msgid_plural = read_po_quoted(&t[12..]);
            s.active = Active::Plural;
        } else if word(t, "msgid") {
            if s.active == Active::Context {
                s.take_fuzzy(); // after a msgctxt it is the same entry
            } else {
                s.begin();
            }
            s.have = true;
            s.cur.msgid = read_po_quoted(&t[5..]);
            s.cur.line = lineno;
            s.active = Active::Id;
        } else if t.starts_with(b"msgstr[") {
            s.have = true;
            let close = t.iter().position(|&c| c == b']');
            let index = if close.is_some() { atoi(&t[7..]) } else { 0 };
            match close {
                Some(close) if (0..=31).contains(&index) => {
                    let i = index as usize;
                    if s.cur.msgstr.len() <= i {
                        s.cur.msgstr.resize(i + 1, Vec::new());
                    }
                    s.cur.msgstr[i] = read_po_quoted(&t[close + 1..]);
                    s.active = Active::Str(i);
                }
                _ => {
                    let shown = &t[..close.map_or(8, |c| c + 1).min(t.len())];
                    eprintln!("{path}:{lineno}: warning: '{}' is not a plural form's msgstr[0..31]; the line is skipped", String::from_utf8_lossy(shown));
                    s.active = Active::Nothing;
                }
            }
        } else if word(t, "msgstr") {
            s.have = true;
            if s.cur.msgstr.is_empty() {
                s.cur.msgstr.push(Vec::new());
            }
            s.cur.msgstr[0] = read_po_quoted(&t[6..]);
            s.active = Active::Str(0);
        } else if t[0] == b'"' {
            let add = read_po_quoted(t);
            match s.active {
                Active::Context => s.cur.context.extend(add),
                Active::Id => s.cur.msgid.extend(add),
                Active::Plural => s.cur.msgid_plural.extend(add),
                Active::Str(i) => {
                    if let Some(m) = s.cur.msgstr.get_mut(i) {
                        m.extend(add);
                    }
                }
                Active::Nothing => {}
            }
        }
    }
    s.flush();
    s.out
}

/// The `Plural-Forms: nplurals=N; plural=EXPR;` of the entry with an empty msgid.
struct PluralHeader {
    found: bool,
    nplurals: i64,
    expr: Vec<u8>,
}

fn find(s: &[u8], what: &str, from: usize) -> Option<usize> {
    s.get(from..)?.windows(what.len()).position(|w| w == what.as_bytes()).map(|i| i + from)
}

fn plural_header(entries: &[PoEntry]) -> PluralHeader {
    let mut h = PluralHeader { found: false, nplurals: 2, expr: Vec::new() };
    for e in entries.iter().filter(|e| e.msgid.is_empty() && e.context.is_empty()) {
        let Some(s) = e.msgstr.first() else { continue };
        let Some(at) = find(s, "nplurals=", 0) else { continue };
        h.found = true;
        h.nplurals = atoi(&s[at + 9..]);
        if let Some(p) = find(s, "plural=", at) {
            let end = find(s, "\n", p).unwrap_or(s.len());
            let mut x = s[p + 7..end].to_vec();
            while x.last().is_some_and(|c| matches!(c, b';' | b' ' | b'\t' | b'\r')) {
                x.pop();
            }
            h.expr = x;
        }
        break;
    }
    h
}

/// A C expression over n, as Plural-Forms writes it.
enum Node {
    N,
    Number(i64),
    Not(Box<Node>),
    Negate(Box<Node>),
    Pick(Box<Node>, Box<Node>, Box<Node>),
    Binary(&'static str, Box<Node>, Box<Node>),
}

struct PluralExpr<'a> {
    s: &'a [u8],
    i: usize,
    depth: u32,
}

/// The binary operators, the loosest first.
const LEVELS: [&[&str]; 6] = [&["||"], &["&&"], &["==", "!="], &["<=", ">=", "<", ">"], &["+", "-"], &["*", "/", "%"]];

impl PluralExpr<'_> {
    fn take(&mut self, t: &str) -> bool {
        while matches!(self.s.get(self.i), Some(b' ' | b'\t')) {
            self.i += 1;
        }
        if !self.s[self.i..].starts_with(t.as_bytes()) {
            return false;
        }
        // `<` must not eat the first half of `<=`, nor `!` of `!=`
        if t.len() == 1 {
            let (a, b) = (t.as_bytes()[0], self.s.get(self.i + 1).copied());
            if (b == Some(b'=') && matches!(a, b'<' | b'>' | b'!')) || (matches!(a, b'&' | b'|') && b == Some(a)) {
                return false;
            }
        }
        self.i += t.len();
        true
    }

    fn ternary(&mut self) -> Option<Node> {
        let c = self.binary(0)?;
        if !self.take("?") {
            return Some(c);
        }
        let t = self.ternary()?;
        if !self.take(":") {
            return None;
        }
        let f = self.ternary()?;
        Some(Node::Pick(Box::new(c), Box::new(t), Box::new(f)))
    }

    fn binary(&mut self, level: usize) -> Option<Node> {
        let Some(ops) = LEVELS.get(level) else { return self.unary() };
        let mut a = self.binary(level + 1)?;
        'more: loop {
            for &op in *ops {
                if self.take(op) {
                    let b = self.binary(level + 1)?;
                    a = Node::Binary(op, Box::new(a), Box::new(b));
                    continue 'more;
                }
            }
            return Some(a);
        }
    }

    fn unary(&mut self) -> Option<Node> {
        // (bounds the recursion: a header is a stranger's text)
        self.depth += 1;
        if self.depth > 200 {
            return None;
        }
        let r = if self.take("!") {
            Node::Not(Box::new(self.unary()?))
        } else if self.take("-") {
            Node::Negate(Box::new(self.unary()?))
        } else {
            self.primary()?
        };
        self.depth -= 1;
        Some(r)
    }

    fn primary(&mut self) -> Option<Node> {
        if self.take("(") {
            let r = self.ternary()?;
            return self.take(")").then_some(r);
        }
        let c = *self.s.get(self.i)?;
        if c == b'n' && self.s.get(self.i + 1).is_none_or(|c| !c.is_ascii_alphanumeric()) {
            self.i += 1;
            return Some(Node::N);
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let mut v = 0i64;
        while let Some(d) = self.s.get(self.i).filter(|d| d.is_ascii_digit() && v < 1_000_000_000) {
            v = v * 10 + i64::from(d - b'0');
            self.i += 1;
        }
        Some(Node::Number(v))
    }

    fn parse(s: &[u8]) -> Option<Node> {
        let mut x = PluralExpr { s, i: 0, depth: 0 };
        let root = x.ternary()?;
        while matches!(x.s.get(x.i), Some(b' ' | b'\t')) {
            x.i += 1;
        }
        (x.i == s.len()).then_some(root)
    }
}

impl Node {
    /// None when it divides by zero for this n.
    fn eval(&self, n: i64) -> Option<i64> {
        Some(match self {
            Node::N => n,
            Node::Number(v) => *v,
            Node::Not(a) => i64::from(a.eval(n)? == 0),
            Node::Negate(a) => a.eval(n)?.wrapping_neg(),
            Node::Pick(c, t, f) => {
                if c.eval(n)? != 0 {
                    t.eval(n)?
                } else {
                    f.eval(n)?
                }
            }
            Node::Binary("&&", a, b) => i64::from(a.eval(n)? != 0 && b.eval(n)? != 0),
            Node::Binary("||", a, b) => i64::from(a.eval(n)? != 0 || b.eval(n)? != 0),
            Node::Binary(op, a, b) => {
                let (a, b) = (a.eval(n)?, b.eval(n)?);
                match *op {
                    "==" => i64::from(a == b),
                    "!=" => i64::from(a != b),
                    "<" => i64::from(a < b),
                    ">" => i64::from(a > b),
                    "<=" => i64::from(a <= b),
                    ">=" => i64::from(a >= b),
                    "+" => a.wrapping_add(b),
                    "-" => a.wrapping_sub(b),
                    "*" => a.wrapping_mul(b),
                    "/" => a.checked_div(b)?,
                    _ => a.checked_rem(b)?,
                }
            }
        })
    }
}

/// What a catalog's plural rule compiles to.
struct PluralFamily {
    label: &'static str,
    nplurals: i64,
    /// rdil_text::i18n::PluralRule's
    rule: &'static str,
    /// the function of i18n::plural, for Function
    function: Option<&'static str>,
    /// the same rule, for matching
    same_as: fn(u64) -> usize,
}

fn slavic(n: u64) -> usize {
    let (m10, m100) = (n % 10, n % 100);
    if m10 == 1 && m100 != 11 {
        0
    } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
        1
    } else {
        2
    }
}

fn families() -> [PluralFamily; 13] {
    let f = |label, nplurals, rule, function, same_as| PluralFamily { label, nplurals, rule, function, same_as };
    [
        f("None", 1, "None", None, |_| 0),
        f("OneOther", 2, "OneOther", None, |n| usize::from(n != 1)),
        f("ZeroOneOther", 2, "ZeroOneOther", None, |n| usize::from(n > 1)),
        f("Icelandic", 2, "Function", Some("icelandic"), plural::icelandic),
        f("Slavic", 3, "Slavic", None, slavic),
        f("Czech/Slovak", 3, "Function", Some("czech"), plural::czech),
        f("Polish", 3, "Function", Some("polish"), plural::polish),
        f("Romanian", 3, "Function", Some("romanian"), plural::romanian),
        f("Lithuanian", 3, "Function", Some("lithuanian"), plural::lithuanian),
        f("Latvian", 3, "Function", Some("latvian"), plural::latvian),
        f("Slovenian", 4, "Function", Some("slovenian"), plural::slovenian),
        f("Irish", 5, "Function", Some("irish"), plural::irish),
        f("Arabic", 6, "Function", Some("arabic"), plural::arabic),
    ]
}

/// The family the header is, by evaluating its expression for every n up to 2000 and a run
/// of large ones. Warns, and gives the common rule of its form count, when none matches.
fn plural_family(h: &PluralHeader, lang: &str) -> PluralFamily {
    let fallback = || {
        let want = if h.nplurals <= 1 { "None" } else if h.nplurals == 3 { "Slavic" } else { "OneOther" };
        families().into_iter().find(|f| f.label == want).expect("one of the families")
    };
    if !h.found {
        return fallback(); // no Plural-Forms: English-like, as gettext assumes
    }
    let why = if h.expr.is_empty() {
        "has no plural= expression".to_string()
    } else if let Some(x) = PluralExpr::parse(&h.expr) {
        let at = |k: i64| if k <= 2000 { k } else { 1_000_000 + (k - 2001) };
        match (0..=2200).map(|k| x.eval(at(k))).collect::<Option<Vec<i64>>>() {
            None => "divides by zero".to_string(),
            Some(got) => {
                let matched = families().into_iter().find(|f| (0..=2200).all(|k| got[k as usize] == (f.same_as)(at(k) as u64) as i64));
                match matched {
                    Some(f) if f.nplurals == h.nplurals => return f,
                    Some(f) => format!("is the {} rule, which has {} forms, under nplurals={}", f.label, f.nplurals, h.nplurals),
                    None => "is not a plural family dilc knows".to_string(),
                }
            }
        }
    } else {
        "is not an expression dilc can read".to_string()
    };
    let fb = fallback();
    eprintln!("rdilc: warning: {lang}.po's Plural-Forms (nplurals={}; plural={}) {why}; compiling it as the {} rule -- some plural strings will pick the wrong form. dilc knows: one form; n != 1; n > 1; Icelandic; Russian and the other East/South Slavic; Czech/Slovak; Polish; Romanian; Lithuanian; Latvian; Slovenian; Irish; Arabic (dil/runtime/dil_plural_rules.h).", h.nplurals, String::from_utf8_lossy(&h.expr), fb.label);
    fb
}

/// The module for one .po, and the line that says what went into it; Err after saying what
/// was wrong.
fn module(src: &[u8], po_path: &str, lang: &str, use_fuzzy: bool) -> Result<(String, String), ()> {
    let raw = parse_po(src, po_path);
    let header = plural_header(&raw);
    let family = plural_family(&header, lang);

    // msgfmt refuses a (context, msgid) given twice
    let mut seen: BTreeMap<(&[u8], &[u8]), usize> = BTreeMap::new();
    let mut twice = false;
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    for e in raw.iter().filter(|e| !(e.msgid.is_empty() && e.context.is_empty())) {
        if let Some(first) = seen.get(&(&e.context[..], &e.msgid[..])) {
            let context = if e.context.is_empty() { String::new() } else { format!(" (msgctxt \"{}\")", text(&e.context)) };
            eprintln!("{po_path}:{}: error: msgid \"{}\"{context} is already translated at line {first}", e.line, text(&e.msgid));
            twice = true;
        } else {
            seen.insert((&e.context, &e.msgid), e.line);
        }
    }
    if twice {
        return Err(());
    }

    let mut fuzzy = 0;
    let mut entries: Vec<&PoEntry> = Vec::new();
    for e in &raw {
        if e.msgid.is_empty() && e.context.is_empty() {
            continue; // the header
        }
        if e.msgstr.first().is_none_or(|m| m.is_empty()) {
            continue; // untranslated: tr() gives the source text
        }
        // msgmerge marks the OLD translation fuzzy when the source changed
        if e.fuzzy && !use_fuzzy {
            fuzzy += 1;
            continue;
        }
        entries.push(e);
    }
    entries.sort_by(|a, b| (&a.context, &a.msgid).cmp(&(&b.context, &b.msgid)));

    let lit = |b: &[u8]| format!("{:?}", text(b));
    let mut o = format!("// Generated by rdilc --compile-catalog from {po_path}. Do not edit.\n\nuse rdil_ui::generated::i18n::{{self, Catalog, CatalogEntry, PluralRule}};\n\npub static CATALOG: Catalog = Catalog {{\n    language: {lang:?},\n    rule: PluralRule::{},\n    entries: &[\n", family.rule);
    for e in &entries {
        let plural: Vec<String> = e.msgstr[1..].iter().map(|p| lit(p)).collect();
        let _ = writeln!(o, "        CatalogEntry {{ context: {}, msgid: {}, msgstr: {}, plural: &[{}] }},", lit(&e.context), lit(&e.msgid), lit(&e.msgstr[0]), plural.join(", "));
    }
    let function = family.function.map_or("None".to_string(), |f| format!("Some(i18n::plural::{f})"));
    let _ = writeln!(o, "    ],\n    plural_fn: {function},\n}};\n\n/// Called when the app starts.\npub fn register() {{\n    i18n::register_catalog(&CATALOG);\n}}");

    let mut said = format!("rdilc: {lang}.po -- {} of {} entries translated, {}-form plurals ({})", entries.len(), raw.len(), header.nplurals, family.label);
    if fuzzy > 0 {
        let _ = write!(said, "; {fuzzy} fuzzy left out (--use-fuzzy keeps them)");
    }
    Ok((o, said))
}

/// The process's exit code.
pub fn compile_catalog(po: &Path, outdir: &Path, emit_to: Option<&Path>, use_fuzzy: bool) -> i32 {
    // a .pot or a .dil would compile to an empty catalog
    let ext = po.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if ext != "po" {
        let what = if ext == "pot" { " is the template -- copy it to <lang>.po and translate it" } else { " is not one" };
        eprintln!("rdilc: --compile-catalog takes a translated .po file; {}{what}", po.display());
        return 2;
    }
    let Ok(src) = std::fs::read(po) else {
        eprintln!("rdilc: cannot read {}", po.display());
        return 1;
    };
    let lang = po.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let Ok((o, said)) = module(&src, &po.display().to_string(), &lang, use_fuzzy) else { return 1 };
    for dir in std::iter::once(outdir).chain(emit_to) {
        if !crate::icons_mode::write_if_changed(&dir.join(format!("{lang}.catalog.rs")), &o) {
            return 1;
        }
    }
    eprintln!("{said}");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    const PO: &[u8] = b"msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);\\n\"\n\nmsgctxt \"Menu\"\nmsgid \"Open\"\nmsgstr \"Ouv\" \"rir\"\n#, fuzzy\nmsgid \"Old\"\nmsgstr \"vieux\"\n\nmsgid \"%n file\"\nmsgid_plural \"%n files\"\nmsgstr[0] \"a\"\nmsgstr[1] \"b\\t\"\nmsgstr[2] \"\\101\\x42\"\n";

    #[test]
    fn a_po_becomes_a_catalog() {
        let (o, said) = module(PO, "ru.po", "ru", false).expect("compiles");
        assert!(o.contains("rule: PluralRule::Slavic"), "{o}");
        assert!(o.contains("CatalogEntry { context: \"\", msgid: \"%n file\", msgstr: \"a\", plural: &[\"b\\t\", \"AB\"] },"), "{o}");
        assert!(o.contains("context: \"Menu\", msgid: \"Open\", msgstr: \"Ouv\""), "{o}");
        assert!(!o.contains("vieux"));
        assert!(said.ends_with("1 fuzzy left out (--use-fuzzy keeps them)"), "{said}");
    }

    #[test]
    fn plural_expressions() {
        let x = PluralExpr::parse(b"(n != 1)").expect("parses");
        assert_eq!((x.eval(1), x.eval(2)), (Some(0), Some(1)));
        assert_eq!(PluralExpr::parse(b"n / 0").expect("parses").eval(1), None);
        assert!(PluralExpr::parse(b"n = 1").is_none());
        let h = PluralHeader { found: true, nplurals: 2, expr: b"n > 1".to_vec() };
        assert_eq!(plural_family(&h, "fr").label, "ZeroOneOther");
    }
}
