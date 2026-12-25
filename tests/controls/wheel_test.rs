//! A wheel that comes in parts of a notch, the time picker's spin boxes, a CodeView's tabs
//! and a long MessageDialog (DIL's tests/controls-core/wheel_1115_probe_dtest.cpp), against
//! screens/wheel-1115-probe.dil: the third controls review of 2026-11-15.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::wheel_1115_probe::Ctl1115Wheel;
use rdil_ui::generated::NoUp;
use rdil_ui::{Cx, ItemId};

type C = Ctl1115Wheel;

struct Run {
    s: Screen<C>,
}

impl Run {
    fn new() -> Run {
        rdil_test_controls::install_font();
        let mut s: Screen<C> = Screen::with(ScreenOptions { width: 700.0, height: 700.0, scale: 1.0, ..Default::default() });
        s.frames(3);
        Run { s }
    }
    /// The wheel over a control's middle, `n` times `part` of a notch.
    fn wheel(&mut self, sel: &str, part: f32, n: usize) {
        let r = self.s.rect(sel);
        for _ in 0..n {
            self.s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, part);
        }
    }
    fn wheel_all(&mut self, part: f32, n: usize) {
        for sel in ["#spin", "#combo", "#tumbler", "#tabs"] {
            self.wheel(sel, part, n);
        }
        self.s.advance(600);
    }
    /// What the page says, and its log emptied for the next step.
    fn take(&mut self) -> String {
        let mut st = String::new();
        self.s.call_with(|k, cx, c| {
            st = k.fn_state(cx, c);
            k.fn_clear(cx, c, &mut NoUp);
        });
        st
    }
    fn time(&mut self) -> String {
        let mut st = String::new();
        self.s.call_with(|k, cx, c| {
            st = k.fn_time(cx, c);
            k.fn_clear(cx, c, &mut NoUp);
        });
        st
    }
}

// A touchpad hands the wheel over as many small parts of a notch; they are gathered into
// notches.
rdil_test!(Ctl1115Wheel, parts_of_a_notch_are_gathered_into_steps, {
    let mut r = Run::new();
    expect_compare!(r.take(), "5 3 3 3 ");
    // Nine tenths away from the person: nothing yet. The tenth: one step.
    r.wheel_all(0.1, 9);
    expect_compare!(r.take(), "5 3 3 3 ");
    r.wheel_all(0.1, 1);
    expect_compare!(r.take(), "6 2 2 2 va");
    // ...and toward them, the same the other way.
    r.wheel_all(-0.25, 4);
    expect_compare!(r.take(), "5 3 3 3 va");
});

// A wheel's whole notch is still a step at once, and a SpinBox takes a fast wheel's several
// notches as that many.
rdil_test!(Ctl1115Wheel, a_whole_notch_is_a_step, {
    let mut r = Run::new();
    r.wheel_all(1.0, 1);
    expect_compare!(r.take(), "6 2 2 2 va");
    r.wheel_all(-1.0, 1);
    expect_compare!(r.take(), "5 3 3 3 va");
    r.wheel("#spin", 3.0, 1);
    expect_compare!(r.take(), "8 3 3 3 v");
});

// A turn the other way starts over: half a notch one way is not owed to the way back.
rdil_test!(Ctl1115Wheel, turning_back_drops_what_was_gathered, {
    let mut r = Run::new();
    r.wheel_all(0.6, 1);
    r.wheel_all(-0.6, 1);
    expect_compare!(r.take(), "5 3 3 3 ");
    r.wheel_all(-0.6, 1);
    expect_compare!(r.take(), "4 4 4 4 va");
});

// The time picker's keyboard mode: its two spin boxes go round the clock.
rdil_test!(Ctl1115Wheel, the_time_pickers_spin_boxes_go_round, {
    let mut r = Run::new();
    expect_compare!(r.time(), "11:59 ");
    let h = r.s.rect("#clock SpinBox:nth(0)");
    let m = r.s.rect("#clock SpinBox:nth(1)");
    // The + at the right end of each. 11 AM up is 12 AM (the period is kept), and up again
    // is 1 AM.
    r.s.tap_at(h.x + h.w - 12.0, h.y + h.h * 0.5);
    r.s.advance(700);
    expect_compare!(r.time(), "0:59 e");
    r.s.tap_at(h.x + h.w - 12.0, h.y + h.h * 0.5);
    r.s.advance(700);
    expect_compare!(r.time(), "1:59 e");
    // 59 minutes up is 00, the hour left alone.
    r.s.tap_at(m.x + m.w - 12.0, m.y + m.h * 0.5);
    r.s.advance(700);
    expect_compare!(r.time(), "1:0 e");
    r.s.tap_at(m.x + 12.0, m.y + m.h * 0.5);
    r.s.advance(700);
    expect_compare!(r.time(), "1:59 e");
});

// A CodeView's tab runs to the next multiple of tabSize columns.
rdil_test!(Ctl1115Wheel, a_code_views_tabs_are_columns, {
    let mut r = Run::new();
    let mut room = 0.0;
    r.s.call_with(|k, cx, c| room = k.fn_row_width(cx, c) as f32);
    let (mut widest, mut plain_end, mut dyed_end) = (0.0f32, 0.0f32, 0.0f32);
    let found: Vec<ItemId> = r.s.find_all("#code Text").iter().filter_map(|f| f.item()).collect();
    let cx = r.s.cx();
    for it in found {
        let b = cx.tree.frame(it);
        let t = cx.tree.text(it).map_or_else(String::new, |t| t.text.clone());
        expect!(!t.contains('\t'));
        if t.chars().count() > 40 {
            widest = b.w;
        }
        if t == "ab  cd  ef" {
            plain_end = b.x + b.w;
        }
        if t == "  ef" {
            dyed_end = b.x + b.w;
        }
    }
    // Four tabs are sixteen columns: the line fits the room made for it.
    expect!(widest > 0.0);
    expect!(widest <= room);
    // The coloured line ends where the plain one does.
    expect!(plain_end > 0.0);
    expect_compare!(dyed_end, plain_end);
});

/// The first Text under `it` whose words start with `head`.
fn text_starting(cx: &Cx, it: Option<ItemId>, head: &str) -> Option<ItemId> {
    let it = it?;
    if cx.tree.text(it).is_some_and(|t| t.text.starts_with(head)) {
        return Some(it);
    }
    // (a MessageDialog's detailedText is a read-only editor, so it can be copied)
    if cx.tree.text_input(it).is_some_and(|t| t.text().starts_with(head)) {
        return Some(it);
    }
    (0..).map_while(|i| cx.tree.child_at(it, i)).find_map(|k| text_starting(cx, Some(k), head))
}

// A MessageDialog whose detailedText is a long trace: the text scrolls between the title
// and the buttons.
rdil_test!(Ctl1115Wheel, a_long_message_scrolls_above_its_buttons, {
    let mut r = Run::new();
    r.s.call_with(|k, cx, c| k.fn_tell(cx, c, &mut NoUp));
    r.s.advance(600);
    let card = rdil_ui::popup::top_frame(r.s.cx());
    let dlg = r.s.find("#message/dlg").item();
    verify!(dlg.is_some());
    let content = dlg.and_then(|d| rdil_ui::popup::popup_of(r.s.cx(), d).content);
    let cx = r.s.cx();
    let trace = text_starting(cx, content, "line 0 of the trace");
    let ok = text_starting(cx, content, "OK");
    verify!(trace.is_some() && ok.is_some());
    let (trace, ok) = (trace.unwrap_or(dlg.unwrap_or(r.s.root())), ok.unwrap_or(r.s.root()));
    // The dialog keeps to the screen, its buttons inside it.
    expect!(card.h <= 700.0);
    let ok_at = r.s.cx().tree.frame(ok);
    expect!(ok_at.y + ok_at.h <= card.y + card.h);
    // A finger drawn up the text moves it; the buttons stay.
    let before = r.s.cx().tree.frame(trace).y;
    let (x, y) = (card.x + card.w * 0.5, card.y + card.h * 0.5);
    r.s.press(1, x, y);
    r.s.pointer_move(1, x, y - 20.0);
    r.s.pointer_move(1, x, y - 100.0);
    r.s.pointer_move(1, x, y - 200.0);
    r.s.release(1, x, y - 200.0);
    r.s.advance(1500);
    expect!(r.s.cx().tree.frame(trace).y < before - 150.0);
    expect_compare!(r.s.cx().tree.frame(ok).y, ok_at.y);
    // ...and still answer.
    r.s.tap_at(ok_at.x + ok_at.w * 0.5, ok_at.y + ok_at.h * 0.5);
    r.s.advance(600);
    expect_compare!(r.s.log(), "A");
});

rdil_test_main!();
