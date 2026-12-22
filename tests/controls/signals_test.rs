//! What the D2 element signals do at run time (DIL's tests/controls-core/signals_dtest.cpp),
//! against screens/signals-test.dil: a list's movement signals and margins, a pinch's
//! on<Prop>Changed, a dialog's aboutToShow / aboutToHide.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::signals_test::SignalsTest;

rdil_test!(Signals, all, {
    rdil_test_controls::install_font();
    let mut s: Screen<SignalsTest> = Screen::with(ScreenOptions { width: 400.0, height: 300.0, scale: 1.0, dt: 0.016, start: 0.0 });
    s.frames(6);

    // The margin before the first row and the one after the last.
    let list = s.list();
    let first = s.cx().tree.list_view(list).and_then(|l| l.item_at_index(0));
    verify2!(first.is_some(), "the first row exists");
    let y = first.map_or(0.0, |f| s.cx().tree.frame(f).y);
    verify2!(y == 10.0, format!("the first row starts below the top margin (got {y})"));
    verify2!(s.content_moves() == 0, "nothing has moved yet");

    // A drag up that lets go at speed: the content moves, is dragged, then flicked, and
    // comes to rest.
    s.press(1, 100.0, 150.0);
    for i in 1..=6 {
        s.pointer_move(1, 100.0, 150.0 - 20.0 * i as f32);
    }
    verify2!(s.drag_starts() == 1, format!("a drag started ({})", s.drag_starts()));
    verify2!(s.move_starts() == 1, format!("a movement started ({})", s.move_starts()));
    verify2!(s.content_moves() > 0, "the content moved");
    verify2!(s.drag_ends() == 0, "the finger is still down");
    s.release(1, 100.0, 30.0);
    verify2!(s.drag_ends() == 1, "the drag ended");
    verify2!(s.flick_starts() == 1, format!("the throw started a flick ({})", s.flick_starts()));
    for _ in 0..400 {
        if s.move_ends() != 0 {
            break;
        }
        s.frame();
    }
    verify2!(s.flick_ends() == 1, format!("the flick ended ({})", s.flick_ends()));
    verify2!(s.move_ends() == 1, format!("the movement ended ({})", s.move_ends()));
    verify2!(s.move_starts() == 1, "still the one movement");
    verify2!(s.drag_starts() == 1, "still the one drag");

    // Two fingers on the pad: active, then a scale that is not one.
    verify2!(s.pinch_states() == 0, "the pinch has not begun");
    s.press(2, 260.0, 100.0);
    s.press(3, 340.0, 100.0);
    for i in 1..=6 {
        s.pointer_move(2, 260.0 - 5.0 * i as f32, 100.0);
        s.pointer_move(3, 340.0 + 5.0 * i as f32, 100.0);
    }
    verify2!(s.pinch_states() >= 1, "the pinch became active");
    verify2!(s.pinched() > 1.2, format!("the pinch reports a scale above one ({})", s.pinched()));
    s.release(2, 230.0, 100.0);
    s.release(3, 370.0, 100.0);
    verify2!(s.pinch_states() >= 2, "the pinch let go");

    // A dialog asked to show, and one sent away, and one that a press outside takes down.
    verify2!(s.shows() == 0, "no dialog yet");
    s.call_with(|k, cx, c| k.set_want(cx, c, true));
    verify2!(s.shows() == 1, format!("about to show ({})", s.shows()));
    verify2!(s.hides() == 0, "not about to hide");
    s.call_with(|k, cx, c| k.set_want(cx, c, false));
    verify2!(s.hides() == 1, format!("about to hide ({})", s.hides()));
    s.call_with(|k, cx, c| k.set_want(cx, c, true));
    verify2!(s.shows() == 2, format!("shown again ({})", s.shows()));
    s.press(4, 4.0, 290.0);
    s.release(4, 4.0, 290.0);
    verify2!(s.hides() == 2, format!("a press outside says it is about to hide ({})", s.hides()));
});

rdil_test_main!();
