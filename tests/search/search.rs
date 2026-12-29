//! DIL's tests/search/search_test.cpp: the kinds of match and their order, the rules each
//! Options switches, the letters a match is made of, and find()'s cheaper answer.
//! Names here are plain ASCII, folded to lower case by the test's own Name -- folding is the
//! caller's, not the engine's. (The scores themselves against DIL's: tools/search-parity.)
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-search/search

use rdil_search::{self as search, Folded, Name, Options, letter_mask};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};

/// A name as written, read folded: what an app's own Name does with its system's tables.
struct Ascii<'a>(&'a [u8]);

impl Name for Ascii<'_> {
    type Unit = u8;
    fn size(&self) -> usize {
        self.0.len()
    }
    fn at(&self, i: usize) -> u8 {
        self.0[i].to_ascii_lowercase()
    }
    fn word_start(&self, i: usize) -> bool {
        if i == 0 {
            return true;
        }
        let (a, b) = (self.0[i - 1], self.0[i]);
        if !a.is_ascii_alphanumeric() {
            return b.is_ascii_alphanumeric();
        }
        (a.is_ascii_lowercase() && b.is_ascii_uppercase()) || a.is_ascii_digit() != b.is_ascii_digit()
    }
    fn stem(&self) -> usize {
        self.0.iter().rposition(|&c| c == b'.').filter(|&dot| dot > 0).unwrap_or(self.size())
    }
    fn letters(&self) -> u64 {
        letter_mask(&self.0.to_ascii_lowercase())
    }
}

fn score(o: &Options, name: &str, needle: &str) -> i32 {
    search::score(&Ascii(name.as_bytes()), needle.as_bytes(), true, o, None)
}

/// Without the letters merely in order.
fn whole_score(o: &Options, name: &str, needle: &str) -> i32 {
    search::score(&Ascii(name.as_bytes()), needle.as_bytes(), false, o, None)
}

fn score_hits(o: &Options, name: &str, needle: &str) -> (i32, Vec<usize>) {
    let mut hits = vec![77]; // emptied first
    let s = search::score(&Ascii(name.as_bytes()), needle.as_bytes(), true, o, Some(&mut hits));
    (s, hits)
}

/// The answer, the place and the letters.
fn find(o: &Options, name: &str, needle: &str, partial: bool) -> (i32, Option<usize>, Vec<usize>) {
    let (mut at, mut hits) = (usize::MAX, Vec::new());
    let r = search::find(&Ascii(name.as_bytes()), needle.as_bytes(), partial, o, Some(&mut at), Some(&mut hits));
    (r, (at != usize::MAX).then_some(at), hits)
}

const FILES: Options = Options::files();
const LAUNCHER: Options = Options::launcher();

rdil_test!(Search, the_kinds_of_match_in_their_order, {
    for o in [&FILES, &LAUNCHER] {
        let whole = score(o, "notes", "notes");
        let start = score(o, "notes for you", "notes");
        let word = score(o, "my notes here", "notes");
        let any = score(o, "mynotes here", "notes");
        let order = score(o, "nine old tests", "nots");
        verify!(whole > start);
        verify!(start > word);
        verify!(word > any);
        verify!(any > order);
        verify!(order > 0);
        compare!(score(o, "notes", "xyz"), 0);
        compare!(score(o, "notes", "notesandmore"), 0);
        compare!(score(o, "", "a"), 0);
    }
});

rdil_test!(Search, letters_in_order_only_when_asked, {
    for o in [&FILES, &LAUNCHER] {
        verify!(score(o, "Visual Studio Code", "vsc") > 0);
        compare!(whole_score(o, "Visual Studio Code", "vsc"), 0);
    }
});

rdil_test!(Search, a_shorter_name_and_an_earlier_place_win, {
    for o in [&FILES, &LAUNCHER] {
        verify!(score(o, "code", "co") > score(o, "code editor deluxe", "co"));
        verify!(score(o, "my code", "code") > score(o, "my own little code", "code"));
    }
});

rdil_test!(Search, the_letters_matched_are_given, {
    let (s, hits) = score_hits(&FILES, "my notes.txt", "notes");
    verify!(s > 0);
    compare!(hits, vec![3, 4, 5, 6, 7]);
    // In order: the best placing, at the word starts, not the leftmost.
    let (s, hits) = score_hits(&FILES, "Visual Studio Code", "vsc");
    verify!(s > 0);
    compare!(hits, vec![0, 7, 14]);
    // With or without them, the score is the same.
    compare!(s, score(&FILES, "Visual Studio Code", "vsc"));
    let (s, hits) = score_hits(&FILES, "notes", "xyz");
    compare!(s, 0);
    verify!(hits.is_empty());
    // A pattern that begins to match and does not leaves none either.
    let (s, hits) = score_hits(&FILES, "song.wav", "s*.mp3");
    compare!(s, 0);
    verify!(hits.is_empty());
});

rdil_test!(Search, an_empty_needle_scores_what_the_options_say, {
    compare!(score(&FILES, "notes", ""), 0);
    compare!(score(&LAUNCHER, "notes", ""), 1);
    compare!(find(&FILES, "notes", "", true).0, 2);
});

rdil_test!(Search, a_name_that_searches_in_turn, {
    // Its at() scores another name: the tables kept per thread are not in its way.
    struct Nested;
    impl Name for Nested {
        type Unit = u8;
        fn size(&self) -> usize {
            3
        }
        fn at(&self, i: usize) -> u8 {
            if score(&FILES, "Visual Studio Code", "vsc") > 0 { b"axb"[i] } else { b'-' }
        }
        fn word_start(&self, i: usize) -> bool {
            i == 0
        }
    }
    let mut hits = Vec::new();
    verify!(search::score(&Nested, b"ab", true, &FILES, Some(&mut hits)) > 0);
    compare!(hits, vec![0, 2]);
});

rdil_test!(Options, wildcards_make_a_pattern_over_the_whole_name, {
    verify!(score(&FILES, "song.mp3", "*.mp3") > 0);
    compare!(score(&FILES, "song.wav", "*.mp3"), 0);
    verify!(score(&FILES, "img_2026_01.jpg", "img_20??*") > 0);
    compare!(score(&FILES, "img_19.jpg", "img_20??*"), 0);
    verify!(score(&FILES, "a.mp3", "*.mp3") > score(&FILES, "a much longer name.mp3", "*.mp3"));
    // Off, a star is a letter like any other.
    compare!(score(&LAUNCHER, "song.mp3", "*.mp3"), 0);
    verify!(score(&LAUNCHER, "5 * 3", "* 3") > 0);
    let (s, hits) = score_hits(&FILES, "song.mp3", "s*.mp3");
    verify!(s > 0);
    compare!(hits, vec![0, 4, 5, 6, 7]);
});

rdil_test!(Options, the_stem_counts_as_the_whole_name, {
    verify!(score(&FILES, "notes.txt", "notes") > score(&FILES, "notes2.txt", "notes"));
    let plain = Options { stem: false, ..FILES };
    verify!(score(&FILES, "notes.txt", "notes") > score(&plain, "notes.txt", "notes"));
});

rdil_test!(Options, words_in_any_order, {
    verify!(whole_score(&LAUNCHER, "Visual Studio Code", "stu vis") > 0);
    compare!(whole_score(&LAUNCHER, "Visual Studio Code", "stu xyz"), 0);
    // Under the needle held as one piece, over its letters merely in order.
    verify!(score(&LAUNCHER, "Visual Studio Code", "stu vis") < score(&LAUNCHER, "a b visual studio code", "visual studio"));
    verify!(score(&LAUNCHER, "Visual Studio Code", "stu vis") > score(&LAUNCHER, "Visual Studio Code", "vsc"));
    // A space typed after a word still finds it.
    verify!(whole_score(&LAUNCHER, "Visual Studio Code", "sual ") > 0);
    // Off: no match unless held as written.
    compare!(whole_score(&FILES, "Visual Studio Code", "stu vis"), 0);
});

rdil_test!(Options, one_letter_only_at_a_words_start, {
    verify!(score(&LAUNCHER, "Notepad", "n") > 0);
    compare!(score(&LAUNCHER, "Notepad", "o"), 0);
    verify!(score(&LAUNCHER, "Visual Studio", "s") > 0);
    verify!(score(&FILES, "Notepad", "o") > 0); // off: anywhere
    // A one-letter word of a longer needle the same.
    verify!(whole_score(&LAUNCHER, "Visual Studio", "visual s") > 0);
    compare!(whole_score(&LAUNCHER, "Visual Studio", "studio i"), 0);
});

rdil_test!(Options, a_short_needle_begins_at_a_word, {
    compare!(score(&LAUNCHER, "Snipping Tool", "np"), 0);
    verify!(score(&LAUNCHER, "Windows PowerShell", "ps") > 0);
    verify!(score(&FILES, "Snipping Tool", "np") > 0); // strict_len 0: anywhere
});

rdil_test!(Options, a_letter_the_name_lacks_is_no_match, {
    compare!(score(&LAUNCHER, "Visual Studio Code", "vsx"), 0);
    verify!(score(&LAUNCHER, "Visual Studio Code", "vso") > 0);
});

rdil_test!(Options, a_bounded_score_stays_under_one_held_as_written, {
    // Every letter at a word's start and beside the one before, with one gap so the name
    // does not hold the needle as written.
    let half = "A1".repeat(150);
    let needle = format!("{half}{half}").to_ascii_lowercase();
    let name = format!("{half}zz{half}");
    let bounded = score(&LAUNCHER, &name, &needle);
    verify!(bounded > 0);
    verify!(bounded <= LAUNCHER.order_most);
    verify!(bounded < LAUNCHER.words_base);
    let loose = Options { order_bounded: false, ..LAUNCHER };
    verify!(score(&loose, &name, &needle) > LAUNCHER.order_most);
});

rdil_test!(Options, a_long_name_takes_the_first_way_found, {
    // Past first_way_past the letters are taken where they are first found.
    let name = format!("a{}a-b", "-".repeat(600));
    let (s, first) = score_hits(&FILES, &name, "ab");
    verify!(s > 0);
    let all = Options { first_way_past: 0, ..FILES };
    // (so far into a long name its score is low: the way is what is looked at)
    let (_, best) = score_hits(&all, &name, "ab");
    compare!(first, vec![0, 603]);
    compare!(best, vec![601, 603]);
});

rdil_test!(Find, held_in_order_or_not_at_all, {
    compare!(find(&FILES, "My Documents", "doc", false), (2, Some(3), vec![3, 4, 5]));
    compare!(find(&FILES, "documents", "dcmn", true), (1, None, vec![0, 2, 4, 6]));
    compare!(find(&FILES, "documents", "dcmn", false).0, 0);
    compare!(find(&FILES, "documents", "xyz", true), (0, None, vec![]));
    compare!(find(&FILES, "song.mp3", "*.mp3", false).0, 2);
    compare!(find(&FILES, "song.wav", "*.mp3", false).0, 0);
});

rdil_test!(Folded, a_name_folded_ahead_of_time, {
    let text = b"visual studio";
    let starts: Vec<bool> = (0..text.len()).map(|i| i == 0 || i == 7).collect();
    let n = Folded { text, starts: Some(&starts), mask: letter_mask(text) };
    verify!(search::score(&n, b"studio", false, &LAUNCHER, None) > LAUNCHER.held);
    verify!(search::score(&n, b"vs", true, &LAUNCHER, None) > 0);
    compare!(search::score(&n, b"vq", true, &LAUNCHER, None), 0);
});

rdil_test!(Folded, any_unit_a_text_is_made_of, {
    let text = "caf\u{e9} \u{65e5}\u{672c}";
    let chars: Vec<char> = text.chars().collect();
    let wide: Vec<u16> = text.encode_utf16().collect();
    let code: Vec<u32> = chars.iter().map(|&c| c.into()).collect();
    let s = search::score(&Folded::new(&chars), &chars[3..], true, &FILES, None);
    verify!(s > FILES.held);
    compare!(search::score(&Folded::new(&wide), &wide[3..], true, &FILES, None), s);
    compare!(search::score(&Folded::new(&code), &code[3..], true, &FILES, None), s);
    compare!(letter_mask(&chars), letter_mask(&wide));
});

rdil_test_main!();
