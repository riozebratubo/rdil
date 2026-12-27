//! Controls review PASS 22 (2026-10-22), the controls passes 1-21 read least: DIL's
//! tests/regress/controls-1022/controls_1022_dtest.cpp against screens/controls-1022-probe.dil.
//! The custom-transition case looks at a picture (`--features grab`); DIL's two printf-only
//! trace lines are left out.

use std::cell::RefCell;
use std::rc::Rc;

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::color_inputs::ColorInputs;
use rdil_test_controls::style::combo_box::ComboBox;
use rdil_test_controls::style::controls_1022_probe::*;
use rdil_test_controls::style::text_field::TextField;
use rdil_ui::generated::NoUp;
use rdil_ui::pick::{self, FolderRequest, OpenRequest, PickHost, PickResult, SaveRequest};
use rdil_ui::{Component, Ctx, Cx, ItemId};

fn opts() -> ScreenOptions {
    ScreenOptions { width: 640.0, height: 500.0, scale: 1.0, dt: 1.0 / 60.0, ..Default::default() }
}

fn screen<T: Component>() -> Screen<T> {
    let mut s: Screen<T> = Screen::with(opts());
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call<T: Component>(s: &mut Screen<T>, f: fn(&mut T, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

/// The control whose root is `it`, as its own type, inside a frame.
fn with_comp<T: Component, C: 'static, R: Default>(s: &mut Screen<T>, it: Option<ItemId>, f: impl FnOnce(&mut C, &mut Cx, &Ctx) -> R) -> R {
    let mut out = R::default();
    s.call_with(|_, cx, c| {
        if let Some(comp) = it.and_then(|i| cx.tree.component_of(i))
            && let Some(Some(v)) = comp.with(cx, |k, cx| k.as_any_mut().downcast_mut::<C>().map(|k| f(k, cx, c)))
        {
            out = v;
        }
    });
    out
}

fn shown<T: Component>(s: &mut Screen<T>, selector: &str) -> bool {
    let f = s.find(selector);
    f.visible(&s.cx().tree)
}

type P = ControlsProbe1022;

rdil_test!(ControlsPass22, stack_view_busy_eats_presses, {
    let mut s = screen::<P>();
    let b = s.rect("#homeBtn");
    call(&mut s, |k, cx, c, up| k.fn_push_b(cx, c, up));
    s.frames(3); // the slide has started; page B is still mostly off to the right
    expect2!(s.rect("#homeBtn").w > 0.0, "home's button is still drawn under the incoming page");
    s.press(1, b.x + b.w * 0.5, b.y + b.h * 0.5);
    s.release(1, b.x + b.w * 0.5, b.y + b.h * 0.5);
    s.settle(2000);
    expect2!(s.home_clicks() == 0, format!("a tap on the page under a push that is still sliding: clicked {} times; the StackView eats presses while busy", s.home_clicks()));
});

rdil_test!(ControlsPass22, stack_view_insert_top_at_zero_tells_both, {
    let mut s = screen::<P>();
    call(&mut s, |k, cx, c, up| k.fn_push_b(cx, c, up));
    s.settle(2000);
    call(&mut s, |k, cx, c, up| k.fn_zero_counts(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_insert_top_at_zero(cx, c, up));
    s.settle(2000);
    expect2!(s.st_depth() == 2 && s.top_is_a(), "insertItem(0, B) on [A, B]: A is the top now");
    expect2!(s.b_deact() == 1, format!("B stopped being the top: deactivated {} times; want 1", s.b_deact()));
    expect2!(s.a_act() == 1, format!("A became the top: activated {} times; want 1", s.a_act()));
});

// A frame longer than the slide (a big window drawn in software) steps it from 0 to 1 at
// once: `slide` ends the frame as it began it, and the pages were never placed -- a pushed
// page stayed hidden, a popped one stayed up (DIL's navtest, 2026-12-27).
rdil_test!(ControlsPass22, stack_view_slide_shorter_than_a_frame_places_pages, {
    let mut s: Screen<P> = Screen::with(ScreenOptions { dt: 0.5, ..opts() });
    s.settle(2000);
    call(&mut s, |k, cx, c, up| k.fn_push_b(cx, c, up));
    s.settle(2000);
    expect2!(s.st_depth() == 2 && shown(&mut s, "#pageB"), "pushed: page B is shown");
    expect2!(!shown(&mut s, "#pageA"), "pushed: page A is hidden");
    call(&mut s, |k, cx, c, up| k.fn_pop_b(cx, c, up));
    s.settle(2000);
    expect2!(s.st_depth() == 1 && shown(&mut s, "#pageA"), "popped: page A is shown");
    expect2!(!shown(&mut s, "#pageB"), "popped: page B is hidden");
    // The stack's own transitions run on an animation of their own.
    call(&mut s, |k, cx, c, up| k.fn_ct_push(cx, c, up));
    s.settle(2000);
    expect2!(shown(&mut s, "#ctB") && !shown(&mut s, "#ctA"), "custom transition: page B replaces page A");
});

rdil_test!(ControlsPass22, nested_stack_back_pops_inner_first, {
    let mut s = screen::<P>();
    call(&mut s, |k, cx, c, up| k.fn_nest_open(cx, c, up));
    s.settle(2000);
    expect2!(s.outer_depth() == 2 && s.inner_depth() == 2, "outer [home, detail], inner [one, two]");
    s.back();
    s.settle(2000);
    expect2!(s.inner_depth() == 1 && s.outer_depth() == 2, format!("Back: inner depth {}, outer depth {}; want the inner stack (on the page shown) popped first: 1 and 2", s.inner_depth(), s.outer_depth()));
});

rdil_test!(ControlsPass22, stack_view_custom_transition_page_fills, {
    let mut s = screen::<P>();
    call(&mut s, |k, cx, c, up| k.fn_ct_push(cx, c, up));
    let mid = s.rect("#ctBFill");
    s.settle(2000);
    let (bx, b) = (s.rect("#ct"), s.rect("#ctBFill"));
    #[cfg(feature = "grab")]
    {
        let g = s.grab();
        if g.ok() {
            let (px, py) = ((bx.x + bx.w * 0.5) as i32, (bx.y + bx.h * 0.5) as i32);
            let i = ((py * g.w + px) * 4) as usize;
            expect2!(g.rgba[i] == 0xc0 && g.rgba[i + 1] == 0x80, "pushEnter opacity, settled: the box shows page B's colour");
        }
    }
    expect2!((mid.w - bx.w).abs() <= 1.0 && (mid.h - bx.h).abs() <= 1.0, format!("pushEnter opacity, mid-move: page B is {mid:?}; the box is {bx:?}"));
    expect2!((b.x - bx.x).abs() <= 1.0 && (b.w - bx.w).abs() <= 1.0 && (b.h - bx.h).abs() <= 1.0, format!("pushEnter opacity, settled: page B is {b:?}; the box is {bx:?}"));
    expect2!((s.ct_b_opacity() - 1.0).abs() < 0.01, format!("page B ends at opacity {}", s.ct_b_opacity()));
    expect2!(!s.ct_a_shown(), "the page under is hidden once the move is over");
});

rdil_test!(ControlsPass22, swipe_view_index_past_end_stays_on_a_page, {
    let mut s = screen::<P>();
    call(&mut s, |k, cx, c, up| k.fn_swipe_to1(cx, c, up));
    s.settle(2000);
    let v = s.rect("#sw");
    expect2!((s.rect("#sw1").x - v.x).abs() <= 1.0, "currentIndex 1: the second page is in view");
    call(&mut s, |k, cx, c, up| k.fn_swipe_to5(cx, c, up));
    s.settle(2000);
    let mut where_ = String::new();
    let mut shown = false;
    for id in ["#sw0", "#sw1", "#sw2"] {
        let r = s.rect(id);
        where_ += &format!(" {id} x {}", r.x);
        shown |= (r.x - v.x).abs() <= 1.0;
    }
    expect2!(shown, format!("SwipeView of 3 pages, currentIndex = 5: no page is in view ({where_}); the ListView ignores an index past its count"));
});

rdil_test!(ControlsPass22, toast_in_narrow_box_not_negative, {
    let mut s = screen::<P>();
    call(&mut s, |k, cx, c, up| k.fn_toast(cx, c, up));
    s.frames(20);
    let l = s.rect("text:'Saved'");
    expect2!(l.w >= 0.0, format!("a toast in a 30 wide ToastManager: its text is {l:?} (negative width)"));
});

type Ct = ControlsProbe1022Ct;

rdil_test!(ControlsPass22, stack_view_custom_transition_alone, {
    let mut s = screen::<Ct>();
    call(&mut s, |k, cx, c, up| k.fn_push_both(cx, c, up));
    s.settle(2000);
    let (c, l) = (s.rect("#ctB"), s.rect("#slB"));
    expect2!(c.w > 290.0, format!("pushEnter opacity alone: page B is {c:?}; the sliding twin's is {l:?}"));
});

rdil_test!(ControlsPass22, stack_view_custom_transition_second_move, {
    let mut s = screen::<Ct>();
    call(&mut s, |k, cx, c, up| k.fn_push_both(cx, c, up));
    s.settle(2000);
    call(&mut s, |k, cx, c, up| k.fn_pop_ct(cx, c, up));
    s.settle(2000);
    call(&mut s, |k, cx, c, up| k.fn_push_ct(cx, c, up));
    s.settle(2000);
    let c = s.rect("#ctB");
    expect2!(c.w > 290.0, format!("pushEnter opacity, pushed a second time: page B is {c:?}"));
});

type A = ControlsProbe1022Anim;

rdil_test!(ControlsPass22, animation_reads_binding_written_before_restart, {
    let mut s = screen::<A>();
    call(&mut s, |k, cx, c, up| k.fn_go_to(cx, c, up));
    s.settle(2000);
    expect2!((s.v() - 50.0).abs() < 0.01, format!("goal = 50; anim.restart() with `to: root.goal`: v ends at {}; expected: 50", s.v()));
    call(&mut s, |k, cx, c, up| k.fn_go_ms(cx, c, up)); // runs 6 frames (100 ms) before we look
    let mid = s.w();
    expect2!(mid > 0.05 && mid < 0.95, format!("ms = 300; anim.restart() with `duration: root.ms`: 100 ms in, w is {mid}; expected: about a third"));
});

rdil_test!(ControlsPass22, busy_indicator_under_hidden_parent_goes_idle, {
    let mut s: Screen<ControlsProbe1022Busy> = Screen::with(opts());
    expect2!(s.settle(600), "a running BusyIndicator inside a hidden Item: the screen settles (asks for no more frames)");
});

rdil_test!(ControlsPass22Fix, animation_refresh_keeps_broken_binding_and_reaches_groups, {
    let mut s = screen::<A>();
    call(&mut s, |k, cx, c, up| k.fn_go_broken(cx, c, up));
    s.settle(2000);
    expect2!((s.v() - 7.0).abs() < 0.01, format!("toAnim.to = 7 written, then goal = 90: v ends at {}; want 7", s.v()));
    call(&mut s, |k, cx, c, up| k.fn_go_seq(cx, c, up));
    s.settle(2000);
    expect2!((s.u() - 33.0).abs() < 0.01, format!("far = 33; seq.restart(): the inner animation ends at {}", s.u()));
});

rdil_test!(ControlsPass22Fix, animation_running_true_reads_fresh_binding, {
    let mut s = screen::<A>();
    call(&mut s, |k, cx, c, up| k.fn_go_run(cx, c, up));
    s.settle(2000);
    expect2!((s.v() - 21.0).abs() < 0.01, format!("goal = 21; toAnim.running = true: v ends at {}", s.v()));
});

rdil_test!(ControlsPass22Fix, color_inputs_keep_hsv_saturation_on_black, {
    let mut s = screen::<ControlsProbe1022Ci>();
    let ci = s.find("#ci").item();
    let (bx, f1) = with_comp(&mut s, ci, |k: &mut ColorInputs, _, _| (Some(k.r#box()), Some(k.f1())));
    with_comp(&mut s, bx, |k: &mut ComboBox, cx, c| k.set_current_index(cx, c, 2)); // HSV
    s.settle(2000);
    s.call_with(|k, cx, c| k.fn_ci_apply(cx, c, &mut NoUp, 1, "50%".into()));
    s.settle(2000);
    let sat = with_comp(&mut s, f1, |k: &mut TextField, cx, c| k.text(cx, c));
    expect2!(sat == "50%", format!("black, HSV mode, S typed 50%: the field shows '{sat}'"));
    s.call_with(|k, cx, c| k.fn_ci_apply(cx, c, &mut NoUp, 2, "100%".into()));
    s.settle(2000);
    let sat2 = with_comp(&mut s, f1, |k: &mut TextField, cx, c| k.text(cx, c));
    expect2!(sat2 == "50%", format!("then V typed 100%: S still shows '{sat2}'"));
});

rdil_test!(ControlsPass22Fix, swipe_view_vertical, {
    type V = ControlsProbe1022Sv;
    let mut s = screen::<V>();
    let (p0, p1) = (s.rect("#v0"), s.rect("#v1"));
    expect2!((p0.w - 200.0).abs() <= 1.0 && (p0.h - 100.0).abs() <= 1.0 && (p1.y - 100.0).abs() <= 1.0 && p1.x.abs() <= 1.0, format!("vertical: page 0 {p0:?}, page 1 {p1:?}; want 200 x 100 each, stacked down"));
    s.swipe_at(100.0, 80.0, 0.0, -70.0, 200);
    s.settle(2000);
    expect2!(s.idx() == 1 && s.rect("#v1").y.abs() <= 1.0, format!("a swipe up: index {}, page 1 at {:?}", s.idx(), s.rect("#v1")));
    call(&mut s, |k, cx, c, up| k.fn_go_to2(cx, c, up));
    s.settle(2000);
    expect2!(s.rect("#v2").y.abs() <= 1.0, format!("currentIndex 2: page 2 at {:?}", s.rect("#v2")));
    call(&mut s, |k, cx, c, up| k.fn_flip(cx, c, up));
    s.settle(2000);
    let (q2, q0) = (s.rect("#v2"), s.rect("#v0"));
    expect2!(q2.x.abs() <= 1.0 && q2.y.abs() <= 1.0 && (q2.h - 100.0).abs() <= 1.0 && q0.y.abs() <= 1.0, format!("flipped to Dil.Horizontal on page 2: page 2 {q2:?}, page 0 {q0:?}"));
});

rdil_test!(ControlsPass22Fix, page_indicator_delegate, {
    let mut s = screen::<ControlsProbe1022Pi>();
    let r = s.rect("#pi");
    expect2!(r.w > 4.0 * 20.0, format!("four 20 dp delegates: the indicator is {r:?}"));
    let sp = (r.w - 4.0 * 20.0) / 5.0; // padding == spacing in every theme
    let x3 = r.x + sp + 2.0 * (20.0 + sp) + 10.0;
    s.press(1, x3, r.y + r.h * 0.5);
    s.release(1, x3, r.y + r.h * 0.5);
    s.settle(2000);
    expect2!(s.pi_cur() == 2 && s.tapped() == 2, format!("tap on the third delegate: current {}", s.pi_cur()));
    let d = s.rect("#pd");
    s.press(1, d.x + d.w - 2.0, d.y + d.h * 0.5);
    s.release(1, d.x + d.w - 2.0, d.y + d.h * 0.5);
    s.settle(2000);
    expect2!(s.pd_cur() == 2, format!("default dots, tap at the right end: current {}", s.pd_cur()));
});

/// A folder picker that remembers what it was asked (DIL's fake_folder hook).
#[derive(Default)]
struct Asked {
    title: String,
    ticket: Option<u32>,
}
struct FakeFolder(Rc<RefCell<Asked>>);
impl PickHost for FakeFolder {
    fn open_file(&mut self, _: &OpenRequest, _: u32) -> bool {
        false
    }
    fn save_file(&mut self, _: &SaveRequest, _: u32) -> bool {
        false
    }
    fn pick_folder(&mut self, req: &FolderRequest, ticket: u32) -> bool {
        let mut a = self.0.borrow_mut();
        (a.title, a.ticket) = (req.title.clone(), Some(ticket));
        true
    }
}

rdil_test!(ControlsPass22Fix, folder_dialog, {
    type F = ControlsProbe1022Fd;
    {
        let mut s = screen::<F>();
        pick::set_host(s.cx(), None);
        call(&mut s, |k, cx, c, up| k.fn_go(cx, c, up));
        s.settle(2000);
        expect2!(s.rej() == 1 && s.acc() == 0, "no folder picker on this host: rejected at once");
    }
    let mut s = screen::<F>();
    let asked = Rc::new(RefCell::new(Asked::default()));
    pick::set_host(s.cx(), Some(Box::new(FakeFolder(asked.clone()))));
    call(&mut s, |k, cx, c, up| k.fn_go(cx, c, up));
    let ticket = asked.borrow().ticket;
    expect2!(asked.borrow().title == "Pick" && ticket.is_some(), "the picker was asked, titled 'Pick'");
    pick::answer(s.cx(), ticket.unwrap_or(0), PickResult { ok: true, path: "C:/exports".into(), ..Default::default() });
    s.settle(2000);
    expect2!(s.acc() == 1 && s.folder() == "C:/exports", format!("picked: accepted {}, selectedFolder '{}'", s.acc(), s.folder()));
    call(&mut s, |k, cx, c, up| k.fn_go(cx, c, up));
    let ticket = asked.borrow().ticket;
    pick::answer(s.cx(), ticket.unwrap_or(0), PickResult::default());
    s.settle(2000);
    expect2!(s.rej() == 1 && s.folder() == "C:/exports", "cancelled: rejected, the folder kept");
});

rdil_test_main!();
