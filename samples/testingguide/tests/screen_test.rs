//! Steps 5 and 6 of docs/TESTING.md: the screen itself, driven headless the way a person
//! drives it on the phone -- taps, typing, keys -- on a virtual clock, and then picture
//! checks against goldens in golden/ (DIL's screen_test.cpp).
//!
//!     cargo test --manifest-path samples/testingguide/tests/Cargo.toml --target-dir target --test screen_test
//!     ... --features grab        # step 6's pictures too (frames drawn through OpenGL)

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{Fixture, compare, compare_near, rdil_test_f, verify, verify2};
use rdil_ui::reflect::{Reflect, Value};
use std::cell::Cell;
use std::rc::Rc;
use testingguide_tests::app;
use testingguide_tests::splitter::Splitter;
use testingguide_tests::theme::Theme;

/// A screen, light, its database already open.
fn screen_with(opts: ScreenOptions, dark: bool) -> Screen<Splitter> {
    Screen::with_setup(opts, move |cx| Theme::set_dark(cx, dark))
}

fn screen() -> Screen<Splitter> {
    screen_with(ScreenOptions::default(), false)
}

/// Every screen test gets a fresh in-memory database before the screen is made, so the
/// screen's own Component.onCompleted (ensure_open) keeps it instead of opening the file
/// the app uses.
#[derive(Default)]
struct SplitterScreen;

impl Fixture for SplitterScreen {
    fn init(&mut self) {
        verify2!(app::open(":memory:"), app::last_error());
    }
    fn cleanup(&mut self) {
        app::close();
    }
}

/// Writes properties the way a binding or a handler would, inside a frame of the screen.
fn set(s: &mut Screen<Splitter>, f: impl FnOnce(&mut Splitter, &mut rdil_ui::Cx, &rdil_ui::Ctx)) {
    s.call_with(f);
}

// ---- step 5: reading, tapping, typing ------------------------------------------------

rdil_test_f!(SplitterScreen, starts_asking_for_the_bill, |f| {
    let mut s = screen();
    s.settle(2000);
    compare!(s.share().to_string(), String::new()); // a DIL property reads as a method
    let hint = s.find("text:'Enter the bill'");
    verify!(hint.visible(&s.cx().tree));
    let save = s.find("#saveButton");
    verify!(!save.enabled(&s.cx().tree)); // nothing to save yet
});

rdil_test_f!(SplitterScreen, typing_the_amount_shows_the_share, |f| {
    let mut s = screen();
    s.settle(2000);
    s.tap("#amountField"); // focus, as a finger would
    s.type_text("12"); // one key event per character, as an IME sends them
    compare!(s.amount().to_string(), "12".to_string());
    compare!(s.share().to_string(), "6.60 each".to_string());
    let label = s.find("text:'6.60 each'");
    verify!(label.visible(&s.cx().tree));
    let save = s.find("#saveButton");
    verify!(save.enabled(&s.cx().tree));
});

rdil_test_f!(SplitterScreen, backspace_edits_the_amount, |f| {
    let mut s = screen();
    s.settle(2000);
    s.tap("#amountField");
    s.type_text("125");
    s.key(rdil_ui::keys::Key_Backspace, 0, "");
    compare!(s.amount().to_string(), "12".to_string());
});

rdil_test_f!(SplitterScreen, writing_a_property_from_the_test, |f| {
    let mut s = screen();
    set(&mut s, |k, cx, c| {
        k.set_amount(cx, c, "10".to_string()); // what a binding or a handler would write
        k.set_people(cx, c, 3);
    });
    s.frame(); // ...and the frame that recomputes what reads them
    compare!(s.share().to_string(), "3.67 for 2, 3.66 for 1".to_string());
    compare!(s.prop("#peopleBox", "value"), "3".to_string()); // the two-way binding wrote the SpinBox
});

rdil_test_f!(SplitterScreen, the_spin_box_buttons_change_people, |f| {
    let mut s = screen();
    set(&mut s, |k, cx, c| k.set_amount(cx, c, "12".to_string()));
    s.settle(2000);
    // The SpinBox's + is its right end: tap 12 dp in from that edge, its middle height. A
    // rect is screen px; tap_at(x, y) takes dp, so divide by the scale.
    let r = s.rect("#peopleBox");
    let scale = 2.625; // ScreenOptions' default
    s.tap_at((r.x + r.w) / scale - 12.0, (r.y + r.h * 0.5) / scale);
    compare!(s.people(), 3);
    compare!(s.share().to_string(), "4.40 each".to_string());
});

rdil_test_f!(SplitterScreen, saving_writes_the_database_and_emits, |f| {
    let mut s = screen();
    s.settle(2000);
    let saved = s.spy("billSaved"); // the screen's own signal
    verify!(saved.valid());

    set(&mut s, |k, cx, c| k.set_amount(cx, c, "12.50".to_string()));
    s.frame();
    s.tap("#saveButton");

    compare!(saved.count(), 1);
    compare!(saved.value(0, 0).map(|v| v.as_int()), Some(1)); // emission 0, argument 0: the count
    compare!(app::bill_count(), 1); // and it really is in the database
    compare!(app::total_cents(), 1250);
    let label = s.find("text:'1 bill(s) saved'");
    verify!(label.visible(&s.cx().tree));
});

rdil_test_f!(SplitterScreen, calling_the_screens_functions, |f| {
    let mut s = screen();
    set(&mut s, |k, cx, c| k.set_amount(cx, c, "8".to_string()));
    s.frame();
    // A function with no arguments, run inside a real frame with the Ctx a handler would
    // get, then a few frames more.
    s.call_with(|k, cx, c| k.fn_save_bill(cx, c, &mut rdil_ui::generated::NoUp));
    compare!(s.saved(), 1);

    // One that takes arguments or answers something.
    let mut text = String::new();
    s.call_with(|k, cx, c| text = k.fn_share_text(cx, c, "100".to_string(), 4, 0));
    compare!(text, "25.00 each".to_string());
});

rdil_test_f!(SplitterScreen, the_signal_reaches_rust, |f| {
    // What an app's own Rust does to hear a DIL signal: attach to the component.
    let mut s = screen();
    let heard = Rc::new(Cell::new(0));
    let h = heard.clone();
    s.attach(Rc::new(move |signal: &str, args: &[Value]| {
        if signal == "billSaved" {
            h.set(args.first().map_or(0, |v| v.as_int()));
        }
    }));
    set(&mut s, |k, cx, c| k.set_amount(cx, c, "5".to_string()));
    s.frame();
    s.tap("#saveButton");
    compare!(heard.get(), 1);
});

rdil_test_f!(SplitterScreen, a_disabled_save_does_nothing, |f| {
    let mut s = screen();
    s.settle(2000);
    let saved = s.spy("billSaved");
    s.tap("#saveButton"); // enabled is false: the tap lands and is ignored
    compare!(saved.count(), 0);
    compare!(app::bill_count(), 0);
});

rdil_test_f!(SplitterScreen, a_refused_save_shows_why, |f| {
    let mut s = screen();
    set(&mut s, |k, cx, c| k.set_amount(cx, c, "0".to_string())); // parses, so Save is enabled; bills.qry refuses it
    s.settle(2000);
    compare!(s.share().to_string(), "0.00 each".to_string());
    let save = s.find("#saveButton");
    verify!(save.enabled(&s.cx().tree));
    s.tap("#saveButton");
    compare!(app::last_error(), "require: a bill needs an amount".to_string());
    compare!(s.status().to_string(), "require: a bill needs an amount".to_string());
    compare!(app::bill_count(), 0);
});

rdil_test_f!(SplitterScreen, a_wider_screen, |f| {
    // ScreenOptions: the size in dp and the density, as on another phone.
    let mut s = screen_with(ScreenOptions { width: 600.0, height: 900.0, scale: 2.0, ..ScreenOptions::default() }, false);
    s.settle(2000);
    let r = s.rect("#amountField");
    compare_near!(r.w, (600.0 - 32.0) * 2.0, 1.0); // fill, less 16 dp padding each side
});

// ---- step 6: pictures ----------------------------------------------------------------

// The default per-pixel tolerance, and no pixel allowed past it: every Screen starts from
// an empty glyph atlas, so a picture does not depend on which tests ran before it.
#[cfg(feature = "grab")]
const PICTURES: rdil_test::grab::MatchOptions = rdil_test::grab::MatchOptions { tolerance: 0.02, max_px: 0 };

#[cfg(feature = "grab")]
fn golden(name: &str) -> String {
    format!("{}/golden/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[cfg(feature = "grab")]
rdil_test_f!(SplitterScreen, picture_empty, |f| {
    let mut s = screen();
    s.settle(2000);
    verify!(s.grab().matches(&golden("splitter_empty.png"), PICTURES));
});

#[cfg(feature = "grab")]
rdil_test_f!(SplitterScreen, picture_filled, |f| {
    let mut s = screen();
    set(&mut s, |k, cx, c| {
        k.set_amount(cx, c, "10".to_string());
        k.set_people(cx, c, 3);
        k.set_tip(cx, c, 15);
    });
    s.settle(2000);
    verify!(s.grab().matches(&golden("splitter_filled.png"), PICTURES));
    // Just one item's rect, cropped out of the same frame.
    verify!(s.grab_of("#shareLabel").matches(&golden("splitter_share.png"), PICTURES));
});

#[cfg(feature = "grab")]
rdil_test_f!(SplitterScreen, picture_dark, |f| {
    let mut s = screen_with(ScreenOptions::default(), true);
    set(&mut s, |k, cx, c| k.set_amount(cx, c, "12".to_string()));
    s.settle(2000);
    verify!(s.grab().matches(&golden("splitter_dark.png"), PICTURES));
});

fn main() {
    #[cfg(feature = "grab")]
    rdil_test::grab::prepare_grab_context();
    std::process::exit(rdil_test::main());
}
