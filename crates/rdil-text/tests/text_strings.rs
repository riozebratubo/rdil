// rdil-text against Unicode's own conformance files and DIL's case data: the port of
// DIL's tests/text-strings/strings_test.cpp (the Unicode half; the string builtins are
// R3's) and normalize_dtest.cpp (NFC/NFD).
//
//   cargo test -p rdil-text --test text_strings
//
// The Unicode files come from tools/unicode/fetch_tests.py (into tools/unicode/ucd/,
// gitignored); without them those tests skip and say how to get them.

use rdil_test::*;
use rdil_text::normalize::{Form, normalize};
use rdil_text::unicode::{grapheme_count, grapheme_end, lower, upper};
use std::path::PathBuf;

fn ucd(version: &str, name: &str) -> Option<String> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/unicode/ucd").join(version).join(name);
    std::fs::read_to_string(p).ok()
}

fn hex_string(field: &str) -> String {
    field.split_whitespace().map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap()).collect()
}

rdil_test!(unicode, case_of_every_code_point, {
    let data = include_str!("data/case_expected.txt");
    let (mut n, mut bad) = (0, 0);
    let mut first = String::new();
    for line in data.lines() {
        let mut f = line.split(';');
        let (cp, up, lo) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
        let src = hex_string(cp);
        n += 1;
        if upper(&src) != hex_string(up) || lower(&src) != hex_string(lo) {
            bad += 1;
            if bad <= 5 {
                first += &format!(" U+{cp}");
            }
        }
    }
    note!(format!("case: {n} code points, {bad} wrong{first}"));
    compare!(bad, 0);
});

rdil_test!(unicode, grapheme_conformance, {
    let Some(text) = ucd("16.0.0", "GraphemeBreakTest.txt") else {
        skip!("no GraphemeBreakTest.txt: run python tools/unicode/fetch_tests.py");
    };
    let (mut n, mut bad) = (0, 0);
    for line in text.lines() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        // "÷ 0020 × 0308 ÷ 0020 ÷": clusters end at each ÷ after the first
        let mut s = String::new();
        let mut ends = vec![];
        let mut cps = 0;
        let mut first = true;
        for w in line.split_whitespace() {
            match w {
                "÷" => {
                    if !first {
                        ends.push(cps);
                    }
                    first = false;
                }
                "×" => {}
                h => {
                    s.push(char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap());
                    cps += 1;
                }
            }
        }
        let mut got = vec![];
        let mut i = 0;
        while i < s.len() {
            i = grapheme_end(&s, i);
            got.push(s[..i].chars().count());
        }
        n += 1;
        if got != ends || grapheme_count(&s) != ends.len() {
            bad += 1;
            if bad <= 5 {
                note!(format!("FAIL grapheme: {line}"));
            }
        }
    }
    note!(format!("graphemes: {n} lines, {bad} wrong"));
    compare!(bad, 0);
});

rdil_test!(unicode, whole_strings, {
    compare!(upper("Straße"), "STRASSE");
    compare!(upper("tschüß"), "TSCHÜSS");
    compare!(lower("ὈΔΥΣΣΕΎΣ"), "ὀδυσσεύς");
    compare!(lower("ΣΑΣ Σ"), "σας σ");
    compare!(upper("农历新年"), "农历新年");
    compare!(lower("İ"), "i\u{307}");
    compare!(upper("ﬁ"), "FI");
    compare!(grapheme_count("😊𩸽"), 2);
    compare!(grapheme_count("👨‍👩‍👧‍👦"), 1);
    compare!(grapheme_count("🇦🇿🇿🇦"), 2);
    compare!(grapheme_count("क्षि"), 1);
});

rdil_test!(normalize, unicode_conformance, {
    let Some(text) = ucd("16.0.0", "NormalizationTest.txt") else {
        skip!("no NormalizationTest.txt: run python tools/unicode/fetch_tests.py");
    };
    let (mut lines, mut bad) = (0, 0);
    let mut first = String::new();
    let nfc = |s: &str| normalize(s, Form::Nfc);
    let nfd = |s: &str| normalize(s, Form::Nfd);
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') || line.starts_with('@') {
            continue;
        }
        let c: Vec<String> = line.split(';').take(5).map(hex_string).collect();
        lines += 1;
        let ok = c[1] == nfc(&c[0])
            && c[1] == nfc(&c[1])
            && c[1] == nfc(&c[2])
            && c[3] == nfc(&c[3])
            && c[3] == nfc(&c[4])
            && c[2] == nfd(&c[0])
            && c[2] == nfd(&c[1])
            && c[2] == nfd(&c[2])
            && c[4] == nfd(&c[3])
            && c[4] == nfd(&c[4]);
        if !ok {
            bad += 1;
            if bad <= 5 {
                first += &format!("\n      {}", line.split('#').next().unwrap());
            }
        }
    }
    note!(format!("{} of {lines} lines{first}", lines - bad));
    compare!(bad, 0);
});

rdil_test!(normalize, everyday, {
    compare!(normalize("e\u{301}", Form::Nfc), "é");
    compare!(normalize("é", Form::Nfd), "e\u{301}");
    compare!(normalize("가", Form::Nfd), "\u{1100}\u{1161}");
    compare!(normalize("\u{1100}\u{1161}", Form::Nfc), "가");
    compare!(normalize("plain ascii", Form::Nfc), "plain ascii");
    compare!(Form::parse("NFD"), Some(Form::Nfd));
    compare!(Form::parse("NFKC"), None);
});

rdil_test!(normalize, lookalikes_of_normal_text, {
    compare!(normalize("Ação, coração", Form::Nfc), "Ação, coração");
    compare!(normalize("Ac\u{327}ão", Form::Nfc), "Ação");
    compare!(normalize("\u{212B}", Form::Nfc), "\u{C5}"); // a singleton
    compare!(normalize("é\u{323}", Form::Nfc), "\u{1EB9}\u{301}"); // the marks reorder
    compare!(normalize("가\u{11A8}", Form::Nfc), "각"); // a syllable and a trailing jamo
    compare!(normalize("\u{BC6}\u{BBE}", Form::Nfc), "\u{BCA}"); // Tamil o's two halves
    compare!(normalize("\u{16D69}\u{16D68}", Form::Nfc), "\u{16D6A}\u{16D67}"); // Kirat Rai
    compare!(normalize("a\u{301}\u{323}", Form::Nfd), "a\u{323}\u{301}"); // canonical order
});

// ---- locale case (DIL's normalize_dtest.cpp locale_case) -------------------------------

use rdil_text::locale_case::{lower_locale, upper_locale};

rdil_test!(locale_case, turkish_i_round_trip, {
    compare!(upper_locale("istanbul", "tr"), "İSTANBUL");
    compare!(lower_locale("İSTANBUL", "tr"), "istanbul");
    compare!(lower_locale("ISPARTA", "tr"), "ısparta");
    compare!(upper_locale("ısparta", "tr"), "ISPARTA");
    compare!(lower_locale("I\u{307}", "tr"), "i"); // I + combining dot above
    compare!(upper_locale("istanbul", "en"), "ISTANBUL"); // without the language
    compare!(lower_locale("İ", "en"), "i\u{307}");
    compare!(upper_locale("i", "az"), "İ"); // Azeri shares the rule
    rdil_text::i18n::set_language("tr"); // the active language when none is given
    compare!(upper_locale("i", ""), "İ");
    rdil_text::i18n::set_language("");
    compare!(lower_locale("ΟΔΟΣ", "tr"), "οδος"); // the final sigma survives
});

rdil_test!(locale_case, lithuanian_dot, {
    compare!(lower_locale("\u{CC}", "lt"), "i\u{307}\u{300}"); // Ì keeps the dot
    compare!(lower_locale("I\u{301}", "lt"), "i\u{307}\u{301}"); // the dot added between
    compare!(upper_locale("i\u{307}\u{300}", "lt"), "I\u{300}"); // upper-casing drops it
    compare!(lower_locale("LABAS", "lt"), "labas");
});

rdil_test_main!();
