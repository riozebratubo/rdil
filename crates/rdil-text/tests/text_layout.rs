// rdil-text's line breaking (and, as it lands, bidi) against Unicode's own conformance
// files: the port of DIL's tests/text-layout/linebreak_dtest.cpp (and bidi_dtest.cpp).
//
//   cargo test -p rdil-text --test text_layout
//
// The Unicode files come from tools/unicode/fetch_tests.py; without them those tests
// skip and say so.

use rdil_test::*;
use rdil_text::linebreak::{Break, breaks};
use rdil_text::tables::linebreak::VERSION as LB_VERSION;
use std::path::PathBuf;

fn ucd(version: &str, name: &str) -> Option<String> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/unicode/ucd").join(version).join(name);
    std::fs::read_to_string(p).ok()
}

/// Where the breaks of `s` fall: '|' an allowed break, '!' a mandatory one, before the
/// character that follows; characters past ASCII as <HEX>.
fn marks(s: &str) -> String {
    let cps: Vec<char> = s.chars().collect();
    let out = breaks(&cps);
    let mut r = String::new();
    for (i, &c) in cps.iter().enumerate() {
        if i > 0 && out[i] == Break::Allowed {
            r.push('|');
        } else if i > 0 && out[i] == Break::Mandatory {
            r.push('!');
        }
        if c.is_ascii() {
            r.push(c);
        } else {
            r += &format!("<{:X}>", c as u32);
        }
    }
    r
}

rdil_test!(LineBreak, unicode_line_break_test, {
    let Some(text) = ucd(LB_VERSION, "LineBreakTest.txt") else {
        skip!("no LineBreakTest.txt: run python tools/unicode/fetch_tests.py");
    };
    // the table and the test are of one Unicode version
    verify2!(text.lines().next().is_some_and(|h| h.contains(LB_VERSION)), "LineBreakTest.txt is not the table's version");
    let (mut total, mut failed) = (0, 0);
    for line in text.lines() {
        let body = line.split('#').next().unwrap();
        if body.trim().is_empty() {
            continue;
        }
        // "× 0041 ÷ 0020 × 0042 ÷": a mark, then a code point, ...
        let mut cps = vec![];
        let mut want = vec![];
        for w in body.split_whitespace() {
            match w {
                "÷" => want.push(true),
                "×" => want.push(false),
                h => cps.push(char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap()),
            }
        }
        total += 1;
        let got = breaks(&cps);
        let ok = want.len() == cps.len() + 1 && (1..cps.len()).all(|i| (got[i] != Break::None) == want[i]);
        if !ok {
            failed += 1;
            if failed <= 5 {
                note!(format!("want {line}"));
            }
        }
    }
    note!(format!("LineBreakTest {LB_VERSION}: {total} lines, {failed} failed"));
    verify!(total > 10000);
    compare!(failed, 0);
});

// what a reader of the text sees
rdil_test!(LineBreak, words_numbers_and_scripts, {
    compare!(marks("hello world"), "hello |world");
    compare!(marks("e-mail me"), "e-|mail |me");
    compare!(marks("-5 apples"), "-5 |apples"); // a minus stays on its number
    compare!(marks("$(12.35) off"), "$(12.35) |off"); // LB25
    compare!(marks("end.Next"), "end.Next"); // IS x AL
    compare!(marks("( word )"), "( word )"); // OP SP* x, x CL
    compare!(marks("a\u{A0}b"), "a<A0>b"); // no-break space
    compare!(marks("日本語"), "<65E5>|<672C>|<8A9E>"); // between ideographs
    compare!(marks("日。本"), "<65E5><3002>|<672C>"); // not before 。
    compare!(marks("a\u{2028}b"), "a<2028>!b"); // LINE SEPARATOR is a must
    compare!(marks("\u{1F1E9}\u{1F1EA}\u{1F1EB}\u{1F1F7}"), "<1F1E9><1F1EA>|<1F1EB><1F1F7>"); // flags in pairs
    compare!(marks("a\u{200B}b"), "a<200B>|b"); // ZERO WIDTH SPACE
});

// ---- bidi ---------------------------------------------------------------------------

use rdil_text::bidi::{self, Dir};
use rdil_text::tables::bidi::VERSION as BIDI_VERSION;

rdil_test!(Bidi, character_test, {
    let Some(text) = ucd(BIDI_VERSION, "BidiCharacterTest.txt") else {
        skip!("no BidiCharacterTest.txt: run python tools/unicode/fetch_tests.py");
    };
    let (mut total, mut failed) = (0, 0);
    for (lineno, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split(';').collect();
        if f.len() < 5 {
            continue;
        }
        let cps: Vec<char> =
            f[0].split_whitespace().map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap()).collect();
        let dir = match f[1].trim() {
            "0" => Dir::Ltr,
            "1" => Dir::Rtl,
            _ => Dir::Auto,
        };
        let want_par: u8 = f[2].trim().parse().unwrap();
        let want_lv: Vec<&str> = f[3].split_whitespace().collect();
        let want_ord: Vec<u32> = f[4].split_whitespace().map(|w| w.parse().unwrap()).collect();
        let n = cps.len();
        let mut levels = vec![0u8; n];
        let para = bidi::resolve(&cps, dir, false, &mut levels);
        let line_lv = bidi::line_levels(&cps, &levels, 0, n, para);
        let mut ok = para == want_par && want_lv.len() == n;
        let removed: Vec<bool> = want_lv.iter().map(|w| *w == "x").collect();
        if ok {
            ok = (0..n).all(|i| removed[i] || line_lv[i] == want_lv[i].parse::<u8>().unwrap());
        }
        if ok {
            let got: Vec<u32> = bidi::reorder(&line_lv).into_iter().filter(|&v| !removed[v as usize]).collect();
            ok = got == want_ord;
        }
        total += 1;
        if !ok {
            failed += 1;
            if failed <= 5 {
                note!(format!("line {}: {line}; got para {para} levels {line_lv:?}", lineno + 1));
            }
        }
    }
    note!(format!("BidiCharacterTest {BIDI_VERSION}: {total} lines, {failed} failed"));
    verify!(total > 90000);
    compare!(failed, 0);
});

// ---- collation (DIL's collate_dtest.cpp) ---------------------------------------------

use rdil_text::collate::{self, Collator, Options};

fn register_all_tailorings() {
    for t in rdil_text::tables::coll::ALL {
        collate::register_tailoring(t, rdil_text::normalize::nfd);
    }
}

/// ICU's answers (node's Intl.Collator), from DIL's pinned oracle files.
fn check_collation(loc: &str) -> (usize, usize, String) {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/unicode/cldr/collation").join(format!("oracle_{loc}.txt"));
    let Ok(text) = std::fs::read_to_string(p) else { return (0, 0, format!("no oracle for {loc}")) };
    let (mut total, mut bad) = (0, 0);
    let mut first = String::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.splitn(4, '\t').collect();
        if f.len() < 4 {
            continue;
        }
        let sign: i32 = f[0].parse().unwrap();
        let o = Options::parse(f[1]);
        let got = collate::compare(f[2], f[3], &o, Some(if loc == "und" { "root" } else { loc }));
        total += 1;
        if got != sign {
            bad += 1;
            if bad <= 4 {
                first += &format!("\n      [{}] '{}' vs '{}': ICU {sign}, rdil {got}", f[1], f[2], f[3]);
            }
        }
    }
    (total, bad, first)
}

rdil_test!(collate, root, {
    register_all_tailorings();
    let (total, bad, first) = check_collation("und");
    verify2!(total > 0, "no oracle");
    note!(format!("und: {} of {total} agree{first}", total - bad));
    compare!(bad, 0);
});

struct LocRow {
    tag: &'static str,
}

rdil_test_rows!(collate, every_tailoring, LocRow, [
    LocRow { tag: "ar" }, LocRow { tag: "cs" }, LocRow { tag: "da" }, LocRow { tag: "de" }, LocRow { tag: "es" },
    LocRow { tag: "et" }, LocRow { tag: "fa" }, LocRow { tag: "fi" }, LocRow { tag: "fr" }, LocRow { tag: "hi" },
    LocRow { tag: "hr" }, LocRow { tag: "hu" }, LocRow { tag: "lt" }, LocRow { tag: "lv" }, LocRow { tag: "nb" },
    LocRow { tag: "pl" }, LocRow { tag: "ro" }, LocRow { tag: "sk" }, LocRow { tag: "sl" }, LocRow { tag: "sv" },
    LocRow { tag: "tr" }, LocRow { tag: "uk" }, LocRow { tag: "ur" }, LocRow { tag: "vi" },
], |row| {
    register_all_tailorings();
    let (total, bad, first) = check_collation(row.tag);
    verify2!(total > 0, "no oracle");
    if bad > 0 {
        note!(format!("{}: {} of {total} agree{first}", row.tag, total - bad));
    }
    compare!(bad, 0);
});

rdil_test!(collate, the_classics_in_a_list, {
    register_all_tailorings();
    let sorted = |loc: &str, v: &[&str]| {
        let c = Collator::new(Some(loc), Options::default());
        let mut v: Vec<&str> = v.to_vec();
        v.sort_by(|a, b| c.ordering(a, b));
        v.join(" ")
    };
    compare!(sorted("de", &["Zebra", "Ärger", "Apfel", "Ofen", "Österreich"]), "Apfel Ärger Ofen Österreich Zebra");
    compare!(sorted("sv", &["öl", "zebra", "ål", "ära", "apa"]), "apa zebra ål ära öl");
    compare!(sorted("es", &["oso", "ñandú", "nube"]), "nube ñandú oso");
    compare!(sorted("cs", &["ivan", "chata", "hrad"]), "hrad chata ivan");
    compare!(sorted("tr", &["ilk", "ıhlamur", "çay", "cam", "dal"]), "cam çay dal ıhlamur ilk");
    compare!(sorted("root", &["item 10", "item 2"]), "item 10 item 2");
});

rdil_test!(collate, numeric_option, {
    let o = Options { numeric: true, ..Options::default() };
    verify!(collate::compare("item 2", "item 10", &o, Some("root")) < 0);
    verify!(collate::compare("2", "10", &o, Some("root")) < 0);
    verify!(collate::compare("x9y", "x10y", &o, Some("root")) < 0);
    verify!(collate::compare("item 2", "item 10", &Options::default(), Some("root")) > 0);
});

rdil_test_main!();
