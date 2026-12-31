//! Every button-like control through the same gestures (DIL's
//! tests/controls-core/buttons_1115_probe_dtest.cpp), against
//! screens/buttons-1115-probe.dil: the controls review of 2026-11-15. The fourteen of them
//! are separate files, so what one does with a tap is checked against what all do.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::buttons_1115_probe::Ctl1115Buttons;
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::keys::{Key_Return, Key_Space};
use rdil_ui::{Cx, ItemId};

type B = Ctl1115Buttons;

/// The probe's own order (its log(k), st(k), click(k)...).
struct Kind {
    id: &'static str,
    /// what a click says, after the press was let go
    click: &'static str,
    /// what letting go over it says
    release: &'static str,
    /// what a press taken away says
    cancel: &'static str,
    /// a press dragged off is still its own (a swiped row)
    owns_drag: bool,
}

const KINDS: [Kind; 14] = [
    Kind { id: "ab", click: "c", release: "r", cancel: "x", owns_drag: false },  // AbstractButton
    Kind { id: "bt", click: "c", release: "r", cancel: "x", owns_drag: false },  // Button
    Kind { id: "tb", click: "c", release: "r", cancel: "x", owns_drag: false },  // ToolButton
    Kind { id: "rb", click: "c", release: "r", cancel: "x", owns_drag: false },  // RoundButton
    Kind { id: "db", click: "c", release: "r", cancel: "x", owns_drag: false },  // DelayButton (let go before it filled)
    Kind { id: "cb", click: "tc", release: "r", cancel: "x", owns_drag: false }, // CheckBox
    Kind { id: "rd", click: "tc", release: "r", cancel: "x", owns_drag: false }, // RadioButton
    Kind { id: "sw", click: "tc", release: "r", cancel: "x", owns_drag: false }, // Switch
    Kind { id: "cd", click: "tc", release: "r", cancel: "x", owns_drag: false }, // CheckDelegate
    Kind { id: "idl", click: "c", release: "r", cancel: "x", owns_drag: false }, // ItemDelegate
    Kind { id: "sd", click: "c", release: "r", cancel: "x", owns_drag: true },   // SwipeDelegate
    Kind { id: "tn", click: "tc", release: "r", cancel: "x", owns_drag: false }, // TabButton
    Kind { id: "mi", click: "cg", release: "r", cancel: "x", owns_drag: false }, // MenuItem: clicked, then triggered
    Kind { id: "mbi", click: "c", release: "", cancel: "", owns_drag: false },   // MenuBarItem: clicked is all it says
];

struct Run {
    s: Screen<B>,
}

impl Run {
    fn new() -> Run {
        rdil_test_controls::install_font();
        let mut s: Screen<B> = Screen::with(ScreenOptions { scale: 1.0, ..Default::default() });
        s.frames(3);
        Run { s }
    }
    fn at(&mut self, k: usize) -> (f32, f32) {
        let q = self.s.rect(&format!("#{}", KINDS[k].id));
        (q.x + q.w * 0.5, q.y + q.h * 0.5)
    }
    /// Long enough since the last click that the next is no double.
    fn fresh(&mut self) {
        self.s.advance(700);
        self.s.call_with(|b, cx, c| {
            b.fn_clear(cx, c, &mut NoUp);
            b.fn_uncheck(cx, c, &mut NoUp);
        });
        self.s.frames(2);
    }
    fn log(&mut self, k: usize) -> String {
        let mut out = String::new();
        self.s.call_with(|b, cx, c| out = b.fn_log(cx, c, k as i32));
        out
    }
    fn pressed(&mut self, k: usize) -> bool {
        let mut out = String::new();
        self.s.call_with(|b, cx, c| out = b.fn_st_(cx, c, k as i32));
        out.starts_with("p=true")
    }
    fn focus(&mut self, k: usize) {
        self.s.call_with(|b, cx, c| b.fn_focus(cx, c, &mut NoUp, k as i32));
        self.s.frames(2);
    }
    fn able(&mut self, k: usize, on: bool) {
        self.s.call_with(|b, cx, c| b.fn_able(cx, c, &mut NoUp, k as i32, on));
        self.s.frames(2);
    }
    fn show(&mut self, k: usize, on: bool) {
        self.s.call_with(|b, cx, c| b.fn_show(cx, c, &mut NoUp, k as i32, on));
        self.s.frames(2);
    }
    fn click(&mut self, k: usize) {
        self.s.call_with(|b, cx, c| b.fn_click(cx, c, &mut NoUp, k as i32));
        self.s.frames(2);
    }
    /// A mouse button down or up, and the frame that routes it (DIL's press(0, x, y, Mouse)).
    fn mouse(&mut self, kind: InputKind, x: f32, y: f32) {
        self.s.input(kind, 0, x, y, PointerDevice::Mouse, LEFT_BUTTON);
        self.s.frame();
    }
    /// "<id>:<log>", what each check compares.
    fn said(&mut self, k: usize) -> String {
        format!("{}:{}", KINDS[k].id, self.log(k))
    }
}

fn want(k: usize, what: &str) -> String {
    format!("{}:{what}", KINDS[k].id)
}

rdil_test!(Ctl1115Buttons, a_tap_and_a_click_say_the_same_on_all_of_them, {
    let mut r = Run::new();
    for (k, kind) in KINDS.iter().enumerate() {
        let (x, y) = r.at(k);
        r.fresh();
        r.s.tap_at(x, y);
        r.s.frames(2);
        expect_compare!(r.said(k), want(k, &format!("{}{}", kind.release, kind.click)));
        r.fresh();
        r.s.hover(x, y);
        r.mouse(InputKind::Press, x, y);
        r.s.frames(2);
        expect!(r.pressed(k));
        r.mouse(InputKind::Release, x, y);
        r.s.frames(2);
        expect_compare!(r.said(k), want(k, &format!("{}{}", kind.release, kind.click)));
        r.s.hover(390.0, 890.0);
        r.s.frames(2);
    }
});

// A mouse resting anywhere in the window is told about again every frame, and that pass
// said "the mouse is not over you" to an area a FINGER was holding.
rdil_test!(Ctl1115Buttons, a_finger_presses_while_a_mouse_rests_elsewhere, {
    let mut r = Run::new();
    r.s.hover(390.0, 890.0);
    r.s.frames(2);
    for (k, kind) in KINDS.iter().enumerate() {
        let (x, y) = r.at(k);
        r.fresh();
        r.s.press(1, x, y);
        r.s.frames(4);
        expect!(r.pressed(k)); // false after the first frame
        r.s.release(1, x, y);
        r.s.frames(3);
        expect_compare!(r.said(k), want(k, &format!("{}{}", kind.release, kind.click))); // "xc"
    }
    // ...and a DelayButton held by that finger fills and says so.
    let (x, y) = r.at(4);
    r.fresh();
    r.s.press(1, x, y);
    r.s.advance(600); // its delay is 300
    expect!(r.log(4).contains('a'));
    r.s.release(1, x, y);
    r.s.frames(2);
});

rdil_test!(Ctl1115Buttons, a_press_taken_away_is_canceled_on_all_of_them, {
    let mut r = Run::new();
    for (k, kind) in KINDS.iter().enumerate() {
        let (x, y) = r.at(k);
        // Let go far off it.
        if !kind.owns_drag {
            r.fresh();
            r.s.press(1, x, y);
            r.s.frames(2);
            r.s.pointer_move(1, x + 300.0, y + 300.0);
            r.s.frames(2);
            expect!(!r.pressed(k));
            r.s.release(1, x + 300.0, y + 300.0);
            r.s.frames(2);
            expect_compare!(r.said(k), want(k, kind.cancel));
        }
        // The host takes the press away.
        r.fresh();
        r.s.press(1, x, y);
        r.s.frames(2);
        r.s.cancel_input();
        r.s.frames(2);
        expect_compare!(r.said(k), want(k, kind.cancel));
        // Disabled under the finger.
        r.fresh();
        r.s.press(1, x, y);
        r.s.frames(2);
        r.able(k, false);
        expect!(!r.pressed(k));
        r.s.release(1, x, y);
        r.s.frames(2);
        r.able(k, true);
        expect_compare!(r.said(k), want(k, kind.cancel));
        // Hidden under the finger.
        r.fresh();
        r.s.press(1, x, y);
        r.s.frames(2);
        r.show(k, false);
        expect!(!r.pressed(k)); // true
        r.s.release(1, x, y);
        r.s.frames(2);
        r.show(k, true);
        expect_compare!(r.said(k), want(k, kind.cancel)); // "rc"
    }
});

rdil_test!(Ctl1115Buttons, space_and_click_do_what_a_tap_does, {
    let mut r = Run::new();
    for (k, kind) in KINDS.iter().enumerate() {
        // Space: held it shows pressed, let go it says what a tap's release does.
        r.fresh();
        r.focus(k);
        r.s.key_down(Key_Space, 0, " ");
        r.s.frames(2);
        expect!(r.pressed(k));
        expect_compare!(r.said(k), want(k, ""));
        r.s.key_up(Key_Space, 0, " ");
        r.s.frames(2);
        expect_compare!(r.said(k), want(k, &format!("{}{}", kind.release, kind.click)));
        // Return clicks a push button, as a desktop's does (controls review 2026-12-25d;
        // it was no button's key) -- not one that is checked and unchecked, nor a row
        // whose Return is its menu's or its own.
        r.fresh();
        r.s.key(Key_Return, 0, "");
        r.s.frames(2);
        let push = matches!(kind.id, "ab" | "bt" | "tb" | "rb" | "db" | "idl" | "sd");
        expect_compare!(r.said(k), want(k, if push { kind.click } else { "" }));
        // click(): every one of them has it, and a disabled one's does nothing.
        r.fresh();
        r.click(k);
        expect_compare!(r.said(k), want(k, kind.click));
        r.fresh();
        r.able(k, false);
        r.click(k);
        let (x, y) = r.at(k);
        r.s.tap_at(x, y);
        r.s.frames(2);
        expect_compare!(r.said(k), want(k, ""));
        r.able(k, true);
    }
});

// `MenuItem { onClicked: ... }`: clicked, then triggered.
rdil_test!(Ctl1115Buttons, a_menu_item_says_clicked_before_triggered, {
    let mut r = Run::new();
    let (x, y) = r.at(12);
    r.fresh();
    r.s.tap_at(x, y);
    r.s.frames(2);
    expect_compare!(r.log(12), "rcg"); // "rg"
});

/// The label under `it`: the Text that says "w" (hidden Texts are measures).
fn text_under(cx: &Cx, it: Option<ItemId>) -> Option<ItemId> {
    let it = it?;
    if !cx.tree.get(it).is_some_and(|n| n.visible) {
        return None;
    }
    if cx.tree.text(it).is_some_and(|t| t.text == "w") {
        return Some(it);
    }
    (0..).map_while(|i| cx.tree.child_at(it, i)).find_map(|k| text_under(cx, Some(k)))
}

// A weight past Medium given to a button that wraps a Button keeps it.
rdil_test!(Ctl1115Buttons, a_wrapped_button_keeps_its_font_weight, {
    let mut r = Run::new();
    for id in ["#heavyRound", "#heavyDelay", "#heavyItem"] {
        let it = r.s.find(id).item();
        let cx = r.s.cx();
        let t = text_under(cx, it).and_then(|t| cx.tree.text(t));
        expect!(t.is_some());
        if let Some(t) = t {
            expect_compare!(format!("{id}:{}", t.font_weight), format!("{id}:700")); // 400
        }
    }
});

rdil_test_main!();
