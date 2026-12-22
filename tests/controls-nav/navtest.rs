//! DIL's tests/controls-nav/navtest/navtest_test.cpp: the suite -- routes
//! declared in routes.nav, served by a Navigator, over a windowless Screen.
//!
//!   N1  a held page opened, its arguments written, popped back to, Back with the page
//!       asked first, `current` and `depth` in bindings
//!   N2  pages created on demand, destroyed once popped
//!   N3  two stacks, placeOf, Back by recency over the shown ones, a page the app moves
//!       staying one entry
//!   N4  Nav.open(url) and <route>Url() against the LINKS prefixes
//!   N5  the back stack persisted and replayed
//!   G3  enums, structs, a query part, defaults, popups, windows
//!
//! Where rdil differs: a route called from Rust is a native emit, heard at the top of the
//! next frame (D41) -- DIL's from a handler is served at once -- so every case lets a frame
//! go by before it looks. DIL's pools count what was made and dropped; rdil has none, and
//! the created pages are counted as the instances created and not yet gone
//! (`Tree::created_count`). NavMeasure (DIL's dirty-bit tally of a hidden held page) has no
//! rdil counterpart and is not ported. Settings are the context's, so a persisted back
//! stack is carried into the next screen's context by hand.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-controls-nav/navtest

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::*;
use rdil_test_controls_nav::pages::{Filter, Seen, Sort};
use rdil_test_controls_nav::persist_shell::PersistShell;
use rdil_test_controls_nav::routes_nav::{Nav, NavRoute};
use rdil_test_controls_nav::shell::Shell;
use rdil_test_controls_nav::split_shell::SplitShell;
use rdil_test_controls_nav::window_shell::WinShell;
use rdil_ui::generated::NoUp;
use rdil_ui::{Component, Cx};

/// A route called as a handler would: inside a frame's turn (served at the next frame's top).
fn in_handler<T: Component>(s: &mut Screen<T>, f: impl FnOnce(&mut Cx)) {
    s.call_with(|_, cx, _| f(cx));
}

/// Past any slide.
fn settle<T: Component>(s: &mut Screen<T>) {
    s.advance(700);
}

/// Matched, and shown with everything holding it.
fn shows<T: Component>(s: &mut Screen<T>, selector: &str) -> bool {
    let Some(mut it) = s.find(selector).item() else { return false };
    let t = &s.cx().tree;
    loop {
        let Some(n) = t.get(it) else { return true };
        if !n.visible {
            return false;
        }
        match n.parent {
            Some(p) => it = p,
            None => return true,
        }
    }
}

fn depth<T: Component>(s: &mut Screen<T>) -> i32 {
    Nav::depth(s.cx())
}

fn current<T: Component>(s: &mut Screen<T>) -> NavRoute {
    Nav::current(s.cx())
}

fn made<T: Component>(s: &mut Screen<T>) -> usize {
    s.cx().tree.created_count()
}

fn open<T: Component>(s: &mut Screen<T>, url: &str) -> bool {
    let mut ok = false;
    in_handler(s, |cx| ok = Nav::fn_open(cx, url.to_string()));
    ok
}

fn wide() -> ScreenOptions {
    ScreenOptions { width: 800.0, height: 600.0, ..ScreenOptions::default() }
}

// ---- N1: routes, one stack, held pages ----

rdil_test!(Nav, starts_with_nothing_routed, {
    let mut s: Screen<Shell> = Screen::new();
    s.frames(3);
    verify!(s.top_is_home());
    compare!(depth(&mut s), 0);
    verify!(current(&mut s) == NavRoute::none);
    verify!(!s.can_go_back());
});

rdil_test!(Nav, opens_a_held_page_with_its_argument, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_book(cx, 42));
    settle(&mut s);
    verify!(s.top_is_book());
    compare!(s.book_shown(), 42);
    compare!(s.stack_depth(), 2);
    compare!(depth(&mut s), 1);
    verify!(current(&mut s) == NavRoute::book);
    verify!(s.on_book()); // a binding on Nav.current
    compare!(s.nav_depth(), 1); // ...and on Nav.depth
    verify!(s.can_go_back());
    verify!(shows(&mut s, "text:'book 42'"));
});

rdil_test!(Nav, the_dil_function_calls_compile_to_the_same, {
    let mut s: Screen<Shell> = Screen::new();
    s.call_with(|k, cx, c| k.fn_open_book(cx, c, &mut NoUp, 5));
    settle(&mut s);
    verify!(s.top_is_book());
    compare!(s.book_shown(), 5);
});

rdil_test!(Nav, reopening_a_held_page_pops_back_to_it, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, Nav::fn_settings);
    settle(&mut s);
    in_handler(&mut s, |cx| Nav::fn_book(cx, 1));
    settle(&mut s);
    compare!(s.stack_depth(), 3);
    compare!(depth(&mut s), 2);
    in_handler(&mut s, Nav::fn_settings);
    settle(&mut s);
    verify!(s.top_is_settings());
    compare!(s.stack_depth(), 2);
    compare!(depth(&mut s), 1); // the book page left the stack, so its entry went
    verify!(current(&mut s) == NavRoute::settings);
});

rdil_test!(Nav, reopening_rewrites_the_arguments, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_book(cx, 1));
    settle(&mut s);
    in_handler(&mut s, |cx| Nav::fn_book(cx, 2));
    settle(&mut s);
    compare!(s.stack_depth(), 2); // not pushed twice
    compare!(s.book_shown(), 2);
    compare!(depth(&mut s), 1);
});

// `reload` (routes.nav's chapter): opened while it is up, the held page goes at once and
// slides in again, with what was over it gone too.
rdil_test!(Nav, a_reload_route_slides_its_page_in_again, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_chapter(cx, 1));
    settle(&mut s);
    compare!(s.stack_depth(), 2);
    in_handler(&mut s, |cx| Nav::fn_chapter(cx, 2));
    s.advance(40);
    verify!(s.stack_slide() < 1.0); // sliding in, not popped back to
    settle(&mut s);
    compare!(s.stack_slide(), 1.0);
    compare!(s.stack_depth(), 2); // still pushed once
    verify!(s.top_is_chapter());
    compare!(s.chapter_shown(), 2);
    compare!(s.chapter_routed(), 2);
    compare!(depth(&mut s), 1);
    verify!(current(&mut s) == NavRoute::chapter);
});

rdil_test!(Nav, a_reload_route_under_another_page_takes_it_off_too, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_chapter(cx, 1));
    settle(&mut s);
    in_handler(&mut s, |cx| Nav::fn_book(cx, 5));
    settle(&mut s);
    compare!(s.stack_depth(), 3);
    in_handler(&mut s, |cx| Nav::fn_chapter(cx, 3));
    s.advance(40);
    verify!(s.stack_slide() < 1.0);
    settle(&mut s);
    compare!(s.stack_depth(), 2);
    verify!(s.top_is_chapter());
    compare!(depth(&mut s), 1); // the book went with it
});

// RN-16: a reload is pop -> setters + routed() -> push, and the page beneath is not told
// it came up and went down again inside the one call.
rdil_test!(Nav, a_reload_pops_then_routes_then_pushes_quietly, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, Nav::fn_settings);
    settle(&mut s);
    in_handler(&mut s, |cx| Nav::fn_chapter(cx, 1));
    settle(&mut s);
    compare!(s.chapter_removals_at_routed(), 0);
    let seen = s.settings_activations();
    in_handler(&mut s, |cx| Nav::fn_chapter(cx, 2));
    settle(&mut s);
    compare!(s.chapter_removals(), 1);
    compare!(s.chapter_removals_at_routed(), 1); // routed() after it came off
    compare!(s.chapter_shown(), 2);
    compare!(s.settings_activations(), seen); // no spurious Activated beneath
    verify!(s.top_is_chapter());
    compare!(s.stack_depth(), 3);
    // ...and when it leaves for real, the page beneath is told as always
    verify!(s.back());
    settle(&mut s);
    verify!(s.top_is_settings());
    compare!(s.settings_activations(), seen + 1);
});

rdil_test!(Nav, without_reload_reopening_does_not_slide, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_book(cx, 1));
    settle(&mut s);
    in_handler(&mut s, |cx| Nav::fn_book(cx, 2));
    s.advance(40);
    compare!(s.stack_slide(), 1.0);
    compare!(s.book_shown(), 2);
});

rdil_test!(Nav, routed_is_called_every_time, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_book(cx, 4));
    settle(&mut s);
    compare!(s.book_routed(), 1);
    compare!(s.book_routed_with(), 4); // after the argument was written
    in_handler(&mut s, |cx| Nav::fn_book(cx, 4)); // the same, while it is on top
    settle(&mut s);
    compare!(s.book_routed(), 2);
    compare!(s.stack_depth(), 2);
});

rdil_test!(Nav, the_page_sees_activation, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, Nav::fn_settings);
    settle(&mut s);
    compare!(s.settings_activations(), 1);
});

rdil_test!(Nav, back_pops_the_routed_page, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_book(cx, 3));
    settle(&mut s);
    verify!(s.back());
    settle(&mut s);
    verify!(s.top_is_home());
    compare!(depth(&mut s), 0);
    verify!(current(&mut s) == NavRoute::none);
    verify!(!s.on_book());
});

rdil_test!(Nav, back_asks_the_page_first, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_book(cx, 3));
    settle(&mut s);
    s.call_with(|k, cx, c| k.fn_keep_back(cx, c, &mut NoUp, true));
    verify!(s.back());
    settle(&mut s);
    verify!(s.top_is_book()); // the page kept the key
    compare!(s.book_back_asked(), 1);
    s.call_with(|k, cx, c| k.fn_keep_back(cx, c, &mut NoUp, false));
    verify!(s.back());
    settle(&mut s);
    verify!(s.top_is_home());
    compare!(s.book_back_asked(), 2); // asked once more, then popped
});

rdil_test!(Nav, nav_back_from_a_handler, {
    let mut s: Screen<Shell> = Screen::new();
    let mut none = true;
    in_handler(&mut s, |cx| none = Nav::fn_back(cx));
    verify!(!none); // nothing routed: false
    in_handler(&mut s, Nav::fn_settings);
    settle(&mut s);
    let mut did = false;
    in_handler(&mut s, |cx| did = Nav::fn_back(cx));
    settle(&mut s);
    verify!(did);
    verify!(s.top_is_home());
});

rdil_test!(Nav, the_apps_own_pop_is_followed, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_book(cx, 9));
    settle(&mut s);
    s.call_with(|k, cx, c| k.fn_pop_stack(cx, c, &mut NoUp));
    settle(&mut s);
    verify!(s.top_is_home());
    compare!(depth(&mut s), 0);
    verify!(!s.on_book());
});

rdil_test!(Nav, a_route_called_from_rust_between_frames, {
    let mut s: Screen<Shell> = Screen::new();
    Nav::fn_book(s.cx(), 11); // not in a frame: held for the next one
    compare!(depth(&mut s), 0);
    settle(&mut s);
    verify!(s.top_is_book());
    compare!(s.book_shown(), 11);
});

rdil_test!(Nav, a_route_before_the_screen_exists, {
    // the link that started the app: asked for before anything is built
    let mut s: Screen<Shell> = Screen::with_setup(ScreenOptions::default(), |cx| Nav::fn_article(cx, "early".into(), "k".into()));
    settle(&mut s);
    verify!(s.on_article());
    verify!(shows(&mut s, "text:'k/early'"));
    compare!(s.stack_depth(), 2);
});

// ---- N2: created pages ----

rdil_test!(Nav, creates_a_page_nobody_wrote, {
    let mut s: Screen<Shell> = Screen::new();
    s.frames(2);
    let before = made(&mut s);
    in_handler(&mut s, |cx| Nav::fn_article(cx, "hello".into(), "news".into()));
    settle(&mut s);
    compare!(made(&mut s), before + 1);
    verify!(s.on_article());
    compare!(s.stack_depth(), 2);
    verify!(shows(&mut s, "text:'news/hello'"));
});

rdil_test!(Nav, a_popped_page_is_destroyed, {
    let mut s: Screen<Shell> = Screen::new();
    s.frames(2);
    let before = made(&mut s);
    in_handler(&mut s, |cx| Nav::fn_article(cx, "a".into(), "k".into()));
    settle(&mut s);
    compare!(made(&mut s), before + 1);
    verify!(s.back());
    settle(&mut s);
    s.frames(3);
    compare!(made(&mut s), before);
    compare!(depth(&mut s), 0);
    // open, back, open again
    in_handler(&mut s, |cx| Nav::fn_article(cx, "b".into(), "k".into()));
    settle(&mut s);
    verify!(shows(&mut s, "text:'k/b'"));
});

rdil_test!(Nav, a_chain_of_one_type, {
    let mut s: Screen<Shell> = Screen::new();
    s.frames(2);
    let before = made(&mut s);
    for n in ["1", "2", "3"] {
        in_handler(&mut s, |cx| Nav::fn_article(cx, n.into(), "x".into()));
        settle(&mut s);
    }
    compare!(s.stack_depth(), 4);
    compare!(depth(&mut s), 3);
    verify!(shows(&mut s, "text:'x/3'"));
    s.back();
    settle(&mut s);
    verify!(shows(&mut s, "text:'x/2'"));
    s.back();
    settle(&mut s);
    s.back();
    settle(&mut s);
    s.frames(3);
    verify!(s.top_is_home());
    compare!(depth(&mut s), 0);
    compare!(made(&mut s), before);
});

rdil_test!(Nav, push_makes_a_fresh_page_over_the_held_one, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_book(cx, 1));
    settle(&mut s);
    let before = made(&mut s);
    s.call_with(|k, cx, c| k.fn_open_fresh_book(cx, c, &mut NoUp, 2));
    settle(&mut s);
    compare!(made(&mut s), before + 1);
    compare!(s.stack_depth(), 3);
    compare!(depth(&mut s), 2);
    compare!(s.book_shown(), 1); // the held one keeps its own
    verify!(shows(&mut s, "text:'book 2'"));
    s.back();
    settle(&mut s);
    verify!(s.top_is_book());
});

rdil_test!(Nav, lists_and_every_scalar_type, {
    let mut s: Screen<Shell> = Screen::new();
    s.call_with(|k, cx, c| k.fn_open_logs(cx, c, &mut NoUp));
    settle(&mut s);
    verify!(shows(&mut s, "text:'3 logs'"));
    verify!(current(&mut s) == NavRoute::logs);
});

// ---- N3: several stacks ----

rdil_test!(NavSplit, place_of_chooses_the_stack, {
    let mut s: Screen<SplitShell> = Screen::with(wide());
    in_handler(&mut s, |cx| Nav::fn_book(cx, 1));
    settle(&mut s);
    verify!(s.book_right());
    compare!(s.left_depth(), 1);
    in_handler(&mut s, Nav::fn_settings);
    settle(&mut s);
    verify!(s.settings_left());
    compare!(depth(&mut s), 2);
    verify!(s.on_settings()); // the newest shown entry
});

// SplitShell's Navigator says `reload: true`: the book (no keyword) slides in again;
// settings, `keep` in routes.nav, is popped back to as before.
rdil_test!(NavSplit, the_navigators_reload_and_a_routes_keep, {
    let mut s: Screen<SplitShell> = Screen::with(wide());
    in_handler(&mut s, |cx| Nav::fn_book(cx, 1));
    settle(&mut s);
    in_handler(&mut s, |cx| Nav::fn_book(cx, 2));
    s.advance(40);
    verify!(s.right_slide() < 1.0);
    settle(&mut s);
    compare!(s.right_depth(), 2);
    verify!(s.book_right());
    in_handler(&mut s, Nav::fn_settings);
    settle(&mut s);
    in_handler(&mut s, Nav::fn_settings);
    s.advance(40);
    compare!(s.left_slide(), 1.0);
    compare!(s.left_depth(), 2);
    compare!(depth(&mut s), 2);
});

rdil_test!(NavSplit, back_pops_the_newest_shown_stack, {
    let mut s: Screen<SplitShell> = Screen::with(wide());
    in_handler(&mut s, |cx| Nav::fn_book(cx, 1));
    settle(&mut s);
    in_handler(&mut s, Nav::fn_settings);
    settle(&mut s);
    verify!(s.back());
    settle(&mut s);
    compare!(s.left_depth(), 1); // settings went first: it was newer
    compare!(s.right_depth(), 2);
    verify!(s.on_book());
    verify!(s.back());
    settle(&mut s);
    compare!(s.right_depth(), 1);
    compare!(depth(&mut s), 0);
});

rdil_test!(NavSplit, a_hidden_stack_is_skipped, {
    let mut s: Screen<SplitShell> = Screen::with(wide());
    in_handler(&mut s, Nav::fn_settings);
    settle(&mut s);
    in_handler(&mut s, |cx| Nav::fn_book(cx, 1));
    settle(&mut s);
    s.call_with(|k, cx, c| k.fn_hide_right(cx, c, &mut NoUp));
    s.frames(2);
    verify!(s.back());
    settle(&mut s);
    compare!(s.left_depth(), 1); // the book is newer, but its stack is hidden
    compare!(s.right_depth(), 2);
});

rdil_test!(NavSplit, a_page_the_app_moves_stays_one_entry, {
    let mut s: Screen<SplitShell> = Screen::with(wide());
    in_handler(&mut s, |cx| Nav::fn_book(cx, 4));
    settle(&mut s);
    s.call_with(|k, cx, c| k.fn_move_book_left(cx, c, &mut NoUp));
    settle(&mut s);
    verify!(s.book_left());
    compare!(s.right_depth(), 1);
    compare!(depth(&mut s), 1);
    verify!(s.back());
    settle(&mut s);
    compare!(s.left_depth(), 1);
    compare!(depth(&mut s), 0);
});

// ---- N4: links ----

rdil_test!(NavLinks, open_matches_every_prefix, {
    let mut s: Screen<Shell> = Screen::new();
    verify!(open(&mut s, "myapp://book/9"));
    settle(&mut s);
    compare!(s.book_shown(), 9);
    verify!(open(&mut s, "https://EXAMPLE.com/app/article/news/hello%20world?utm=x#top"));
    settle(&mut s);
    verify!(shows(&mut s, "text:'news/hello world'"));
    verify!(open(&mut s, "book/10")); // a bare path
    settle(&mut s);
    compare!(s.book_shown(), 10);
});

rdil_test!(NavLinks, open_refuses, {
    let mut s: Screen<Shell> = Screen::new();
    verify!(!open(&mut s, "myapp://book/x")); // not an int
    verify!(!open(&mut s, "myapp://book/1/2")); // a hole too many
    verify!(!open(&mut s, "myapp://books/1")); // a literal mismatch
    verify!(!open(&mut s, "other://book/1")); // not the app's scheme
    verify!(!open(&mut s, "https://example.com/application/book/1")); // a prefix is whole segments
    verify!(!open(&mut s, "myapp://book/99999999999")); // does not fit an int
    verify!(!open(&mut s, "myapp://article/k/bad%2")); // a broken escape
    settle(&mut s);
    compare!(depth(&mut s), 0);
});

// RN-20: a bare link is no segments, not one empty one.
rdil_test!(NavLinks, an_empty_link_opens_no_one_hole_route, {
    let mut s: Screen<Shell> = Screen::new();
    verify!(!open(&mut s, "myapp://"));
    verify!(!open(&mut s, "myapp:"));
    settle(&mut s);
    compare!(depth(&mut s), 0);
    verify!(open(&mut s, "myapp://zz"));
    settle(&mut s);
    verify!(current(&mut s) == NavRoute::anything);
});

rdil_test!(NavLinks, every_type_parses, {
    let mut s: Screen<Shell> = Screen::new();
    verify!(open(&mut s, "myapp://tint/ff8000/true/0.5"));
    verify!(open(&mut s, "myapp://tint/ff800080/1/2"));
    verify!(!open(&mut s, "myapp://tint/ff800/1/2")); // five hex digits
    verify!(!open(&mut s, "myapp://tint/ff8000/yes/2")); // not a bool
    verify!(!open(&mut s, "myapp://tint/ff8000/0/2x")); // not a number
});

rdil_test!(NavLinks, url_builds_the_first_form, {
    let mut s: Screen<Shell> = Screen::new();
    compare!(Nav::fn_book_url(s.cx(), 42), "myapp://book/42".to_string());
    compare!(Nav::fn_article_url(s.cx(), "a b/c".into(), "news".into()), "myapp://article/news/a%20b%2Fc".to_string());
    compare!(Nav::fn_tint_url(s.cx(), rdil_ui::Color::rgba(255, 128, 0, 255), true, 0.5), "myapp://tint/ff8000ff/true/0.5".to_string());
    let link = Nav::fn_article_url(s.cx(), "a b/c".into(), "news".into());
    verify!(open(&mut s, &link));
    settle(&mut s);
    verify!(shows(&mut s, "text:'news/a b/c'")); // round trip
});

rdil_test!(NavLinks, the_runtime_helpers, {
    use rdil_ui::navigator as n;
    let p = ["myapp:", "https://example.com/app"];
    compare!(n::strip_link("myapp:book/1", &p), Some("book/1".to_string()));
    compare!(n::strip_link("https://example.com/app", &p), Some(String::new()));
    verify!(n::strip_link("mailto:x", &p).is_none());
    let mut v = 0i32;
    verify!(n::parse("-12", &mut v));
    compare!(v, -12);
    verify!(!n::parse("1e3", &mut v));
    verify!(!n::parse("-", &mut v));
    let mut xs: Vec<i32> = Vec::new();
    verify!(n::parse("1,2,3", &mut xs));
    compare!(xs.len(), 3);
    verify!(n::parse("", &mut xs));
    compare!(xs.len(), 0);
    let ss: Vec<String> = vec!["a,b".into(), String::new(), "c\td".into()];
    let mut back: Vec<String> = Vec::new();
    verify!(n::parse(&n::text(&ss), &mut back));
    verify!(back == ss);
});

// ---- N5: persisted ----

const KEY: &str = "dil.nav.Nav";

/// What the first screen persisted, put into the next one's context before it is built:
/// the same app started again.
fn restarted<T: Component>(saved: String) -> Screen<T> {
    Screen::with_setup(ScreenOptions::default(), move |cx| rdil_ui::settings::set_string(cx, KEY, &saved))
}

rdil_test!(NavPersist, written_and_replayed, {
    let saved = {
        let mut s: Screen<PersistShell> = Screen::new();
        in_handler(&mut s, |cx| Nav::fn_book(cx, 7));
        settle(&mut s);
        in_handler(&mut s, |cx| Nav::fn_article(cx, "tab\tbed".into(), "k".into()));
        settle(&mut s);
        let t = rdil_ui::settings::get_string(s.cx(), KEY, "");
        compare!(t, "book\t7\narticle\ttab%09bed\tk\n".to_string());
        t
    };
    // the same app, started again: the stack comes back, without the slide
    let mut s: Screen<PersistShell> = restarted(saved);
    s.frames(3);
    compare!(s.stack_depth(), 3);
    compare!(s.book_shown(), 7);
    compare!(depth(&mut s), 2);
    verify!(current(&mut s) == NavRoute::article);
    verify!(shows(&mut s, "text:'k/tab\tbed'"));
    verify!(s.back());
    settle(&mut s);
    verify!(s.top_is_book());
    compare!(rdil_ui::settings::get_string(s.cx(), KEY, ""), "book\t7\n".to_string());
});

// RN-19: a `.push()` copy over the held page is persisted as `book+` and replayed as a
// fresh copy, not onto the held page.
rdil_test!(NavPersist, a_pushed_copy_is_replayed_as_a_copy, {
    let saved = {
        let mut s: Screen<PersistShell> = Screen::new();
        in_handler(&mut s, |cx| Nav::fn_book(cx, 1));
        settle(&mut s);
        in_handler(&mut s, Nav::fn_settings);
        settle(&mut s);
        s.call_with(|k, cx, c| k.fn_open_fresh_book(cx, c, &mut NoUp, 2));
        settle(&mut s);
        compare!(s.stack_depth(), 4);
        let t = rdil_ui::settings::get_string(s.cx(), KEY, "");
        compare!(t, "book\t1\nsettings\nbook+\t2\n".to_string());
        t
    };
    let mut s: Screen<PersistShell> = restarted(saved);
    s.frames(3);
    compare!(s.stack_depth(), 4);
    compare!(s.book_shown(), 1); // the held one keeps its own
    compare!(depth(&mut s), 3);
    verify!(shows(&mut s, "text:'book 2'"));
});

rdil_test!(NavPersist, a_stale_line_is_skipped, {
    let mut s: Screen<PersistShell> = restarted("book\tnot-a-number\ngone\t1\nbook\t3\n".into());
    s.frames(3);
    compare!(s.book_shown(), 3);
    compare!(depth(&mut s), 1);
});

rdil_test!(NavPersist, off_writes_nothing, {
    let mut s: Screen<Shell> = Screen::new();
    in_handler(&mut s, |cx| Nav::fn_book(cx, 7));
    settle(&mut s);
    compare!(rdil_ui::settings::get_string(s.cx(), KEY, "none"), "none".to_string());
});

// ---- enums, structs, a query part, defaults, popups, windows ----

rdil_test!(NavG3, an_enum_is_a_segment_by_its_name, {
    let mut s: Screen<Shell> = Screen::new();
    Seen::set_sort(s.cx(), Sort::ByTitle);
    verify!(open(&mut s, "myapp://sorted/ByDate"));
    settle(&mut s);
    verify!(Seen::sort(s.cx()) == Sort::ByDate);
    verify!(!open(&mut s, "myapp://sorted/Nope"));
});

rdil_test!(NavG3, a_query_part_with_a_struct_flattened, {
    let mut s: Screen<Shell> = Screen::new();
    verify!(open(&mut s, "myapp://search/hello?page=4&sort=ByDate&f.from=9&f.tags=a%20b,c"));
    settle(&mut s);
    compare!(Seen::q(s.cx()), "hello".to_string());
    compare!(Seen::page(s.cx()), 4);
    verify!(Seen::sort(s.cx()) == Sort::ByDate);
    compare!(Seen::from(s.cx()), 9);
    compare!(Seen::tag_count(s.cx()), 2);
    compare!(Seen::first_tag(s.cx()), "a b".to_string());
});

rdil_test!(NavG3, what_a_link_leaves_out_is_the_default, {
    let mut s: Screen<Shell> = Screen::new();
    verify!(open(&mut s, "myapp://search/hi"));
    settle(&mut s);
    compare!(Seen::q(s.cx()), "hi".to_string());
    compare!(Seen::page(s.cx()), 1);
    verify!(Seen::sort(s.cx()) == Sort::ByTitle);
    compare!(Seen::from(s.cx()), 0);
    compare!(Seen::tag_count(s.cx()), 0);
    verify!(!open(&mut s, "myapp://search/hi?page=abc")); // there, and not an int
});

rdil_test!(NavG3, a_call_that_stops_short_passes_the_defaults, {
    let mut s: Screen<Shell> = Screen::new();
    s.call_with(|k, cx, c| k.fn_open_search(cx, c, &mut NoUp, "q1".into()));
    settle(&mut s);
    compare!(Seen::q(s.cx()), "q1".to_string());
    compare!(Seen::page(s.cx()), 1);
    s.call_with(|k, cx, c| k.fn_open_search_all(cx, c, &mut NoUp, "q2".into(), 6));
    settle(&mut s);
    compare!(Seen::page(s.cx()), 6);
    compare!(Seen::from(s.cx()), 7);
    compare!(Seen::first_tag(s.cx()), "x".to_string());
});

rdil_test!(NavG3, the_link_builder_writes_the_query, {
    let mut s: Screen<Shell> = Screen::new();
    let mut url = String::new();
    s.call_with(|k, cx, c| url = k.fn_search_link(cx, c, &mut NoUp, "a/b".into()));
    compare!(url, "myapp://search/a%2Fb?page=3&sort=ByDate&f.from=2024&f.tags=a%20b,c".to_string());
    // ...and opens what it says
    verify!(open(&mut s, &url));
    settle(&mut s);
    compare!(Seen::q(s.cx()), "a/b".to_string());
    compare!(Seen::from(s.cx()), 2024);
    compare!(Seen::first_tag(s.cx()), "a b".to_string());
    let f = Filter { from: 1, tags: vec!["p q".into()] };
    compare!(rdil_ui::navigator::text(&f), "from%3D1%26tags%3Dp%2520q".to_string());
});

rdil_test!(NavG3, a_popup_route_opens_over_the_top_page_and_back_closes_it, {
    let mut s: Screen<Shell> = Screen::new();
    Seen::set_confirms_open(s.cx(), 0);
    s.call_with(|k, cx, c| k.fn_open_book(cx, c, &mut NoUp, 3));
    settle(&mut s);
    let before = depth(&mut s);
    s.call_with(|k, cx, c| k.fn_open_confirm(cx, c, &mut NoUp, 3));
    settle(&mut s);
    compare!(Seen::confirms_open(s.cx()), 1);
    compare!(Seen::confirm_for(s.cx()), 3);
    compare!(depth(&mut s), before + 1);
    verify!(current(&mut s) == NavRoute::confirm);
    verify!(s.top_is_book());
    verify!(s.back());
    settle(&mut s);
    compare!(Seen::confirms_open(s.cx()), 0);
    compare!(depth(&mut s), before);
    verify!(current(&mut s) == NavRoute::book);
});

rdil_test!(NavG3, a_link_to_a_popup_opens_the_page_under_it_first, {
    let mut s: Screen<Shell> = Screen::new();
    Seen::set_confirms_open(s.cx(), 0);
    verify!(open(&mut s, "myapp://book/8/confirm"));
    settle(&mut s);
    verify!(s.top_is_book());
    compare!(s.book_shown(), 8);
    compare!(Seen::confirms_open(s.cx()), 1);
    compare!(Seen::confirm_for(s.cx()), 8);
});

rdil_test!(NavG3, nav_in_a_window_picks_that_windows_navigator, {
    let mut s: Screen<WinShell> = Screen::new();
    s.frames(3);
    compare!(s.main_depth(), 1);
    compare!(s.pane_depth(), 1);
    s.call_with(|k, cx, c| k.fn_settings_in_window(cx, c, &mut NoUp));
    settle(&mut s);
    compare!(s.pane_depth(), 2);
    compare!(s.main_depth(), 1);
    s.call_with(|k, cx, c| k.fn_settings_here(cx, c, &mut NoUp));
    settle(&mut s);
    compare!(s.main_depth(), 2); // nothing pressed in the window: the main window's
    compare!(s.pane_depth(), 2);
});

rdil_test_main!();
