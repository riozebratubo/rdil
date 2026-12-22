//! `global X controller` (D51): its body-less functions call the object registered with
//! `X::set_controller(cx, ..)`, through the `XController` trait rdilc writes; with none
//! registered they do nothing and answer the default. A test registers a fake to see what
//! the screen asks. DIL's tests/lang-global-controller/global_controller_test.cpp; the
//! controller is the context's here (each Screen starts with none), so DIL's
//! `set_controller(nullptr)` between tests has nothing to do.

use rdil_test::screen::Screen;
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_lang_global_controller::controller_probe::{ControllerProbe, Pins, PinsController, Ref};
use rdil_ui::generated::NoUp;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Seen {
    unpinned: Vec<String>,
    prefix: String,
}

struct FakePins(Rc<RefCell<Seen>>);

impl PinsController for FakePins {
    fn unpin(&self, _: &mut Cx, pin: Ref) {
        self.0.borrow_mut().unpinned.push(format!("{}#{}", pin.screen, pin.at));
    }
    fn is_pinned(&self, _: &mut Cx, key: String) -> bool {
        key == "a"
    }
    fn label(&self, _: &mut Cx, at: i32) -> String {
        format!("{}{at}", self.0.borrow().prefix)
    }
}

type S = Screen<ControllerProbe>;

/// Registered before the screen is built, as DIL's test registers first: a binding that
/// asks the controller is worked out as the screen starts.
fn screen(fake: Option<&Rc<RefCell<Seen>>>) -> S {
    let fake = fake.cloned();
    let mut s: S = Screen::with_setup(Default::default(), move |cx| {
        if let Some(f) = fake {
            Pins::set_controller(cx, Box::new(FakePins(f)));
        }
    });
    s.frame();
    s
}

fn read<R>(s: &mut S, f: impl FnOnce(&ControllerProbe) -> R) -> R {
    let mut out = None;
    s.call_with(|p, _, _| out = Some(f(p)));
    out.unwrap()
}

fn seen() -> Rc<RefCell<Seen>> {
    Rc::new(RefCell::new(Seen { prefix: "pin ".into(), ..Default::default() }))
}

rdil_test!(GlobalController, calls_reach_the_registered_controller, {
    let fake = seen();
    let mut s = screen(Some(&fake));
    verify!(read(&mut s, |p| p.pinned()));
    compare!(read(&mut s, |p| p.label().to_string()), "pin 3");

    s.call_with(|p, cx, c| p.fn_unpin_it(cx, c, &mut NoUp));
    compare!(fake.borrow().unpinned.clone(), vec!["DISPLAY1#2".to_string()]);
});

rdil_test!(GlobalController, a_binding_follows_its_reads, {
    let fake = seen();
    let mut s = screen(Some(&fake));
    compare!(read(&mut s, |p| p.label().to_string()), "pin 3");

    // label() reads(revision): a new revision is what re-reads it.
    fake.borrow_mut().prefix = "app ".into();
    let r = Pins::revision(s.cx());
    Pins::set_revision(s.cx(), r + 1);
    s.frame();
    compare!(read(&mut s, |p| p.label().to_string()), "app 3");
});

rdil_test!(GlobalController, with_none_registered_a_call_does_nothing, {
    let mut s = screen(None);
    verify!(!read(&mut s, |p| p.pinned())); // bool's default
    compare!(read(&mut s, |p| p.label().to_string()), ""); // string's default
    s.call_with(|p, cx, c| p.fn_unpin_it(cx, c, &mut NoUp)); // no panic
});

rdil_test!(GlobalController, a_native_body_stays_its_own, {
    let mut s = screen(None);
    let mut got = 0;
    s.call_with(|p, cx, c| got = p.fn_twice_of(cx, c, &mut NoUp, 21));
    compare!(got, 42);
});

rdil_test_main!();
