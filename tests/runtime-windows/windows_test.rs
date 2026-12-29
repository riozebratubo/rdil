//! The Windows global and rdil_ui::window (DIL's tests/runtime-windows/windows_test.cpp):
//! every Window in one place, windows created while running, whose each one is, what a
//! modal one blocks, what may be asked of one, and where one was left.
//!
//! A desktop host is stood in for by a WindowHost that opens nothing: with one installed, a
//! Window is a window of its own (as on Windows, Linux and the Mac) and its frames are not
//! the screen's.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-runtime-windows/windows_test

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, expect2, rdil_test, rdil_test_main, verify};
use rdil_test_runtime_windows::windows_probe::{Tally, WindowsProbe};
use rdil_ui::generated::NoUp;
use rdil_ui::values::{Ctx, SessionId};
use rdil_ui::window::{self, WindowHost, WindowId, WindowState};
use rdil_ui::{Cx, Rect};
use std::cell::RefCell;
use std::rc::Rc;

type Probe = WindowsProbe;

/// What the stand-in host was told, by title.
#[derive(Default)]
struct Told {
    opened: Vec<String>,
    closed: Vec<String>,
    forgotten: Vec<String>,
    titles: Vec<(WindowId, String)>,
    next: u32,
}

struct Host(Rc<RefCell<Told>>);

impl WindowHost for Host {
    fn open(&mut self, id: WindowId, w: &WindowState) -> SessionId {
        let mut t = self.0.borrow_mut();
        t.opened.push(w.title.clone());
        t.titles.retain(|x| x.0 != id);
        t.titles.push((id, w.title.clone()));
        t.next += 1;
        SessionId(0x1000 + t.next)
    }
    fn close(&mut self, _id: WindowId, w: &WindowState) {
        self.0.borrow_mut().closed.push(w.title.clone());
    }
    // the host hears that a state is about to be destroyed: it drops its record of it
    fn forget(&mut self, id: WindowId) {
        let mut t = self.0.borrow_mut();
        let title = t.titles.iter().find(|x| x.0 == id).map(|x| x.1.clone()).unwrap_or_default();
        t.forgotten.push(title);
    }
}

fn options() -> ScreenOptions {
    ScreenOptions { width: 400.0, height: 300.0, ..ScreenOptions::default() }
}

/// A screen with the stand-in host installed, and what it is told.
fn hosted() -> (Screen<Probe>, Rc<RefCell<Told>>) {
    hosted_with(|_| {})
}

fn hosted_with(more: impl FnOnce(&mut Cx)) -> (Screen<Probe>, Rc<RefCell<Told>>) {
    let told = Rc::new(RefCell::new(Told::default()));
    let t = told.clone();
    let s = Screen::with_setup(options(), move |cx| {
        rdil_test_runtime_windows::dil_init_modules(cx);
        window::set_host(cx, Box::new(Host(t)));
        more(cx);
    });
    (s, told)
}

fn id_of(cx: &Cx, title: &str) -> Option<WindowId> {
    window::state_of(cx, window::find(cx, title))
}

fn state<'a>(cx: &'a Cx, title: &str) -> Option<&'a WindowState> {
    id_of(cx, title).and_then(|id| window::state(cx, id))
}

fn visible(s: &mut Screen<Probe>, title: &str) -> bool {
    state(s.cx(), title).is_some_and(|w| w.visible)
}

macro_rules! call {
    ($s:expr, $f:ident) => {
        $s.call_with(|k, cx, c| k.$f(cx, c, &mut NoUp))
    };
}

const CAP: usize = 2000;

rdil_test!(Windows, registry_follows_shown_and_hidden, {
    let (mut s, told) = hosted();
    verify!(s.settle(CAP));
    compare!(s.listed(), 9); // tool, inner, free, given, kept, appModal, appModal2, helper, stuck
    compare!(s.open(), 0);
    compare!(s.up(), 0);

    let before = s.changes();
    call!(s, fn_show_tool);
    verify!(s.settle(CAP));
    compare!(s.open(), 1);
    compare!(s.up(), 1);
    verify!(s.changes() > before);
    compare!(told.borrow().opened.clone(), vec!["Tool".to_string()]);

    // asked through Windows: hidden in the next frame, by the Window itself
    call!(s, fn_hide_all);
    verify!(s.settle(CAP));
    compare!(s.open(), 0);
    verify!(!visible(&mut s, "Tool"));

    call!(s, fn_show_tool_through_windows);
    verify!(s.settle(CAP));
    compare!(s.open(), 1);
});

rdil_test!(Windows, created_while_running, {
    let (mut s, told) = hosted();
    verify!(s.settle(CAP));
    let listed = s.listed();
    let inits = Tally::inits(s.cx());

    call!(s, fn_open_doc);
    verify!(s.settle(CAP));
    call!(s, fn_open_doc);
    verify!(s.settle(CAP));
    compare!(Tally::inits(s.cx()), inits + 2); // the derived component's own onCompleted ran
    compare!(s.listed(), listed + 2);
    compare!(s.open(), 2);
    // shown in the handler that made it: opened once its bindings ran, with its title and size
    verify!(told.borrow().opened.iter().any(|t| t == "doc 2"));
    compare!(state(s.cx(), "doc 2").map(|w| (w.width, w.height)), Some((300, 200)));
    compare!(s.held_title(), "doc 2".to_string()); // a handle given to a `property Window`
    verify!(visible(&mut s, "doc 1"));
    // in the overlay, as a written Window is: not one of the container's children
    let bx = s.find("#box").item();
    verify!(bx.is_some_and(|b| s.cx().tree.get(b).is_some_and(|n| n.kids().is_empty())));

    // closed through Windows: onClosing is asked, and it may say no
    call!(s, fn_veto_last);
    let closings = Tally::closings(s.cx());
    call!(s, fn_close_last_through_windows);
    verify!(s.settle(CAP));
    compare!(Tally::closings(s.cx()), closings + 1);
    compare!(s.open(), 2);

    // closeAll() asks each: doc 1 goes and, destroyOnClose, is destroyed
    call!(s, fn_close_all);
    verify!(s.settle(CAP));
    compare!(s.open(), 1); // doc 2 said no again
    compare!(s.listed(), listed + 1);
    verify!(window::find(s.cx(), "doc 1").is_none());
    verify!(window::find(s.cx(), "doc 2").is_some());
    // the host hears of the destroyed one -- after it was closed -- and of no other
    compare!(told.borrow().forgotten.clone(), vec!["doc 1".to_string()]);
    verify!(told.borrow().closed.iter().any(|t| t == "doc 1"));
});

// Three onClosing, one based on another and the last native: the first to refuse is the answer.
rdil_test!(Windows, every_closing_is_asked, {
    let (mut s, _told) = hosted();
    verify!(s.settle(CAP));
    call!(s, fn_open_strict);
    verify!(s.settle(CAP));
    let open = s.open();
    let (base, own) = (Tally::closings(s.cx()), Tally::stricter(s.cx()));
    // (what each refuses; how often each was asked by then; whether the window is still open)
    for (veto, keep, hold, asked, stricter, stays) in [(true, false, false, 1, 0, true), (false, true, false, 2, 1, true), (false, false, true, 3, 2, true), (false, false, false, 4, 3, false)] {
        s.call_with(move |p, cx, c| p.fn_strict_answers(cx, c, &mut NoUp, veto, keep, hold));
        call!(s, fn_close_strict);
        verify!(s.settle(CAP));
        compare!(Tally::closings(s.cx()), base + asked);
        compare!(Tally::stricter(s.cx()), own + stricter);
        compare!(s.open(), if stays { open } else { open - 1 });
    }
    // native on an instance, with no other to go before it
    call!(s, fn_show_stuck);
    verify!(s.settle(CAP));
    compare!(s.open(), open);
    call!(s, fn_close_stuck);
    verify!(s.settle(CAP));
    compare!(s.open(), open);
});

rdil_test!(Windows, from_delegates, {
    let (mut s, _told) = hosted();
    verify!(s.settle(CAP));
    let listed = s.listed();
    call!(s, fn_add_names);
    verify!(s.settle(CAP));
    compare!(s.listed(), listed + 4);
    verify!(window::find(s.cx(), "rep a").is_some() && window::find(s.cx(), "inst b").is_some());
    // a Repeater's Window is not placed among the items next to the Repeater
    let rb = s.find("#repBox").item();
    let kids: Vec<_> = rb.and_then(|b| s.cx().tree.get(b).map(|n| n.kids().to_vec())).unwrap_or_default();
    for k in kids {
        verify!(window::state_of(s.cx(), Some(k)).is_none());
    }
});

rdil_test!(Windows, ownership, {
    let (mut s, _told) = hosted();
    verify!(s.settle(CAP));
    call!(s, fn_show_tool);
    call!(s, fn_show_inner);
    call!(s, fn_show_free);
    call!(s, fn_show_given);
    verify!(s.settle(CAP));
    call!(s, fn_read_owners);
    verify!(s.inner_owned_by_tool()); // written inside it
    verify!(s.given_owned_by_tool()); // transientParent: tool
    verify!(s.free_independent());
    verify!(s.tool_owned_by_app());

    // what belongs to a window goes down with it; the independent one stays
    call!(s, fn_hide_tool);
    verify!(s.settle(CAP));
    verify!(!visible(&mut s, "Inner"));
    verify!(!visible(&mut s, "Given"));
    verify!(visible(&mut s, "Free"));
    compare!(s.open(), 1);
});

rdil_test!(Windows, modality, {
    let (mut s, _told) = hosted();
    verify!(s.settle(CAP));
    call!(s, fn_show_tool);
    call!(s, fn_show_free);
    call!(s, fn_show_kept);
    verify!(s.settle(CAP));
    call!(s, fn_read_blocked);
    verify!(!s.tool_blocked() && !s.app_blocked());

    // WindowModal: its whole hierarchy -- what it belongs to and their others --
    // but not an independent window's
    call!(s, fn_show_inner);
    verify!(s.settle(CAP));
    call!(s, fn_read_blocked);
    verify!(s.tool_blocked());
    verify!(s.app_blocked());
    verify!(s.kept_blocked());
    verify!(!s.free_blocked());
    verify!(!s.inner_blocked());

    // ApplicationModal, belonging to tool: everything but itself and what belongs to it
    call!(s, fn_show_app_modal);
    verify!(s.settle(CAP));
    call!(s, fn_read_blocked);
    verify!(s.free_blocked());
    verify!(s.kept_blocked());
    verify!(s.tool_blocked());
    verify!(s.inner_blocked());
    verify!(!s.app_modal_blocked());

    // a second ApplicationModal one, shown later: the newest answers first
    call!(s, fn_show_app_modal2);
    verify!(s.settle(CAP));
    call!(s, fn_read_blocked);
    verify!(!s.app_modal2_blocked());
    verify!(s.app_modal_blocked());
    // what belongs to the newest is not blocked by an older one either
    call!(s, fn_show_helper);
    verify!(s.settle(CAP));
    call!(s, fn_read_blocked);
    verify!(!s.helper_blocked());

    call!(s, fn_hide_app_modal);
    verify!(s.settle(CAP));
    call!(s, fn_read_blocked);
    verify!(!s.app_modal2_blocked());
    verify!(s.free_blocked()); // appModal2 still blocks it
});

// A `property Window` kept past its Window (destroyOnClose) names nothing, or a live window
// made later in its place -- never a freed one.
rdil_test!(Windows, stale_value_names_nothing, {
    let (mut s, _told) = hosted();
    verify!(s.settle(CAP));
    call!(s, fn_open_doc);
    verify!(s.settle(CAP));
    compare!(s.held_title(), "doc 1".to_string());
    call!(s, fn_close_all);
    verify!(s.settle(CAP));
    verify!(window::find(s.cx(), "doc 1").is_none());
    compare!(s.held_title(), String::new());
    call!(s, fn_make_others);
    verify!(s.settle(CAP));
    s.frames(3);
    let now = s.held_title().to_string();
    verify!(now.is_empty() || window::find(s.cx(), &now).is_some());
});

rdil_test!(Windows, last_request_wins, {
    let (mut s, _told) = hosted();
    verify!(s.settle(CAP));
    call!(s, fn_show_tool);
    verify!(s.settle(CAP));
    call!(s, fn_hide_then_show_tool);
    verify!(s.settle(CAP));
    verify!(visible(&mut s, "Tool"));
});

rdil_test!(Windows, focus, {
    let (mut s, _told) = hosted();
    verify!(s.settle(CAP));
    call!(s, fn_show_tool);
    verify!(s.settle(CAP));
    compare!(s.front_title(), String::new()); // the app's own window
    verify!(s.app_has_keys());

    let tool = id_of(s.cx(), "Tool");
    window::activated(s.cx(), tool);
    verify!(s.settle(CAP));
    compare!(s.front_title(), "Tool".to_string());
    let found = window::find(s.cx(), "Tool");
    verify!(s.front() == found);

    window::activated(s.cx(), None); // another app has the keyboard
    verify!(s.settle(CAP));
    verify!(!s.app_has_keys());
    compare!(s.front_title(), String::new());

    window::activated(s.cx(), Some(WindowId::MAIN));
    verify!(s.settle(CAP));
    verify!(s.app_has_keys());
    compare!(s.front_title(), String::new());
});

rdil_test!(Windows, by_use_names_the_one_used_last, {
    let (mut s, _told) = hosted();
    verify!(s.settle(CAP));
    call!(s, fn_show_tool);
    verify!(s.settle(CAP));
    verify!(window::by_use(s.cx()).is_empty()); // none has had the keyboard

    let tool = id_of(s.cx(), "Tool");
    window::activated(s.cx(), tool);
    window::activated(s.cx(), Some(WindowId::MAIN)); // the app's own is not in the order
    window::activated(s.cx(), None); // and another app having it changes nothing
    let found = window::find(s.cx(), "Tool");
    verify!(found.is_some());
    compare!(window::by_use(s.cx()), found.into_iter().collect::<Vec<_>>());
});

rdil_test!(Windows, cascade, {
    let (mut s, _told) = hosted();
    verify!(s.settle(CAP));
    call!(s, fn_show_tool);
    call!(s, fn_show_free);
    verify!(s.settle(CAP));
    let tool = id_of(s.cx(), "Tool").expect("listed");
    window::moved(s.cx(), tool, 100, 80, 200, 100, 2);
    call!(s, fn_cascade);
    verify!(s.settle(CAP));
    compare!(state(s.cx(), "Tool").map(|w| w.x), Some(100));
    compare!(state(s.cx(), "Free").map(|w| (w.x, w.y)), Some((130, 110)));
});

rdil_test!(Windows, remembered_between_runs, {
    let store = std::env::temp_dir().join(format!("rdil-windows-remember-{}.settings", std::process::id()));
    let _ = std::fs::remove_file(&store);
    {
        let st = store.clone();
        let (mut s, _told) = hosted_with(move |cx| rdil_ui::settings::open(cx, st));
        verify!(s.settle(CAP));
        call!(s, fn_show_kept);
        verify!(s.settle(CAP));
        // where the user left it, as the host reports it; then maximised
        let kept = id_of(s.cx(), "Kept").expect("listed");
        window::moved(s.cx(), kept, 140, 90, 500, 350, 2);
        window::moved(s.cx(), kept, 0, 0, 1920, 1000, 4);
        call!(s, fn_hide_kept);
        verify!(s.settle(CAP));
        rdil_ui::settings::flush(s.cx());
    }
    {
        // as the next run finds it
        let st = store.clone();
        let (mut s, _told) = hosted_with(move |cx| rdil_ui::settings::open(cx, st));
        verify!(s.settle(CAP));
        call!(s, fn_show_kept);
        verify!(s.settle(CAP));
        let k = state(s.cx(), "Kept").cloned();
        verify!(k.is_some());
        let k = k.unwrap_or_default();
        compare!((k.x, k.y, k.width, k.height), (140, 90, 500, 350));
        compare!(k.visibility, 4); // show() of one left maximised
        verify!(k.placed);
    }
    let _ = std::fs::remove_file(&store);
});

// A toast is drawn over the app's own screen, not also in the frame of a window of the
// host's own: it was laid out and drawn in a popup menu's window and every Window's, which
// kept redrawing while it showed (DIL review 2026-11-03e).
rdil_test!(Windows, toast_only_on_the_app_screen, {
    rdil_test_runtime_windows::install_font();
    let mut s: Screen<Probe> = Screen::with_setup(options(), rdil_test_runtime_windows::dil_init_modules);
    verify!(s.settle(CAP));
    rdil_ui::toast::show(s.cx(), "Saved", 0);
    s.frames(20); // on screen, past its fade-in

    let own = s.cx().tree.new_session();
    let r = Rect::new(0.0, 0.0, 200.0, 120.0);
    let drawn_in = |s: &mut Screen<Probe>, app_screen: bool| {
        // on the screen's clock: the toast is timed from the frame that showed it
        let c = Ctx { scale: 1.0, dt: 0.016, bounds: r, px: 1.0, time: s.now(), session: own };
        let mut dl = rdil_render::draw::DrawList::new();
        dl.begin(rdil_render::draw::ClipRect { x0: 0.0, y0: 0.0, x1: r.w, y1: r.h });
        let cx = s.cx();
        if app_screen {
            rdil_ui::popup::overlay::paint(cx, &c, &mut dl, &mut |_, _, _| {});
        } else {
            rdil_ui::popup::overlay::paint_layers(cx, &c, &mut dl, &mut |_, _, _| {});
        }
        dl.vertex_count()
    };
    let in_window = drawn_in(&mut s, false);
    let on_screen = drawn_in(&mut s, true);
    s.cx().tree.delete_session(own);
    rdil_ui::toast::cancel_all(s.cx());
    expect2!(on_screen > 0, "the toast draws on the app's screen");
    compare!(in_window, 0);
});

rdil_test_main!();
