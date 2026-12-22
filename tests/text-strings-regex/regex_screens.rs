//! DIL's tests/text-strings regex-screen.cpp and regex2-screen.cpp: a regexp built while
//! running from a screen's own properties, remade when they change, and a pattern that is
//! not one; then exec(), matchAll(), lastIndex, named groups, a match read as JavaScript's
//! array, lookbehind and \p{...} in literals, and \p refused in a pattern made while running
//! in a REGEX app without REGEX_UNICODE.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-text-strings-regex/regex_screens

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::*;
use rdil_test_text_strings_regex::regex2_screen::Regex2Screen;
use rdil_test_text_strings_regex::regex_screen::RegexScreen;

fn opts() -> ScreenOptions {
    ScreenOptions { width: 200.0, height: 200.0, scale: 1.0, ..ScreenOptions::default() }
}

rdil_test!(RegexScreens, a_regexp_made_while_running, {
    let mut s: Screen<RegexScreen> = Screen::with(opts());
    s.frame();
    verify2!(s.t_valid(), "b+ is valid");
    compare!(s.t_replaced(), "a_cBBd");
    compare!(s.t_count(), 1);
    verify!(s.t_test());

    s.call_with(|k, cx, c| k.set_flags(cx, c, "gi".into()));
    s.frame();
    compare!(s.t_replaced(), "a_c_d"); // remade when its flags change
    compare!(s.t_count(), 2);

    s.call_with(|k, cx, c| k.set_pattern(cx, c, "(".into()));
    s.frame();
    verify2!(!s.t_valid(), "( is not a pattern");
    verify2!(!s.t_error().is_empty(), "and says why");
    compare!(s.t_replaced(), "abbcBBd"); // an invalid regexp replaces nothing
    verify!(!s.t_test());

    s.call_with(|k, cx, c| {
        k.set_pattern(cx, c, "[bc]{2}".into());
        k.set_flags(cx, c, String::new());
    });
    s.frame();
    compare!(s.t_replaced(), "a_cBBd"); // first match only without g, case kept
});

rdil_test!(RegexScreens, exec_groups_lookbehind_and_properties, {
    let mut s: Screen<Regex2Screen> = Screen::with(opts());
    s.frame();
    compare!(s.t_year(), "2026");
    compare!(s.t_month_by_name(), "10");
    compare!(s.t_index(), 3);
    compare!(s.t_first(), "2026");
    compare!(s.t_length(), 4);
    verify2!(s.t_no_match(), "exec(s) == null when nothing matches");
    compare!(s.t_all(), 2);
    compare!(s.t_behind(), "cost $N and $N");
    compare!(s.t_prop(), "_n\u{ef}code _____");
    compare!(s.t_swap(), "Lovelace, Ada");
    if rdil_regex::PROPS {
        // a build that has the tables (a workspace test build, through rdilc): a pattern
        verify2!(s.t_runtime_valid(), "\\p in a pattern made while running, with Unicode's tables built in, is a pattern");
    } else {
        verify2!(!s.t_runtime_valid(), "\\p in a pattern made while running, without REGEX_UNICODE, is no pattern");
        verify2!(s.t_runtime_error().contains("REGEX_UNICODE"), s.t_runtime_error());
    }
    verify2!(s.t_runtime_named(), "a named group in a pattern made while running");

    s.tap_at(50.0, 50.0);
    s.frames(2);
    compare!(s.log(), "2026@3;10@8;17@11;1999@18;01@23;02@26;from5:26|2026|1999|ab2");
    compare!(s.last_seen(), 0); // lastIndex back at 0 once exec finds nothing
});

rdil_test_main!();
