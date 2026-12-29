//! `global X native "crate::jobs"`: its body-less functions are direct calls of the app's
//! Rust functions -- by the .dil's name (in snake case) in a module or a type, through a
//! pattern (`{name}`, `{snake}` after an object), or one function named outright -- and a
//! handler's `when (...)` runs it only when the test holds. DIL's
//! tests/lang-global-native/global_native_test.cpp.

use rdil_test::screen::Screen;
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_lang_global_native::jobs::LOG;
use rdil_test_lang_global_native::native_probe::{Jobs, NativeProbe};
use rdil_ui::generated::NoUp;

type S = Screen<NativeProbe>;

fn screen() -> S {
    let mut s: S = Screen::with_setup(Default::default(), |_| {});
    s.frame();
    s
}

fn read<R>(s: &mut S, f: impl FnOnce(&NativeProbe) -> R) -> R {
    let mut out = None;
    s.call_with(|p, _, _| out = Some(f(p)));
    out.unwrap()
}

rdil_test!(GlobalNative, a_bodyless_function_calls_the_modules_function, {
    LOG.with(|l| l.borrow_mut().clear());
    let mut s = screen();
    verify!(read(&mut s, |p| p.pinned()));

    s.call_with(|p, cx, c| p.fn_cancel_it(cx, c, &mut NoUp));
    s.call_with(|p, cx, c| p.fn_unpin_it(cx, c, &mut NoUp));
    compare!(LOG.with(|l| l.borrow().clone()), vec!["cancel 7".to_string(), "unpin DISPLAY1#2".to_string()]);
});

rdil_test!(GlobalNative, a_binding_follows_its_reads, {
    let mut s = screen();
    compare!(read(&mut s, |p| p.label().to_string()), "rev 0 at 3");
    Jobs::set_revision(s.cx(), 4);
    s.frame();
    compare!(read(&mut s, |p| p.label().to_string()), "rev 4 at 3");
});

rdil_test!(GlobalNative, a_function_names_its_own_and_a_native_body_stays, {
    let mut s = screen();
    let (mut resumed, mut twice) = (0, 0);
    s.call_with(|p, cx, c| resumed = p.fn_resume_it(cx, c, &mut NoUp));
    s.call_with(|p, cx, c| twice = p.fn_twice_of(cx, c, &mut NoUp, 21));
    compare!(resumed, 50);
    compare!(twice, 42);
});

rdil_test!(GlobalNative, patterns_name_object_and_type, {
    rdil_test_lang_global_native::Store::reset();
    let mut s = screen();
    compare!(read(&mut s, |p| p.four()), 4);
    compare!(read(&mut s, |p| p.copied()), 7);
    let mut name = String::new();
    let mut sum = 0;
    s.call_with(|p, cx, c| name = p.fn_name_it(cx, c, &mut NoUp));
    s.call_with(|p, cx, c| {
        p.fn_add_it(cx, c, &mut NoUp, 5);
    });
    s.call_with(|p, cx, c| sum = p.fn_add_it(cx, c, &mut NoUp, 6));
    compare!(name, "New folder (2)");
    compare!(sum, 11);
});

rdil_test!(HandlerWhen, a_signals_handler_takes_only_its_own, {
    let mut s = screen();
    Jobs::asked(s.cx(), 1, "one ".to_string());
    Jobs::asked(s.cx(), 2, "two ".to_string());
    Jobs::asked(s.cx(), 3, "three ".to_string());
    Jobs::asked(s.cx(), 2, "again".to_string());
    s.frame();
    compare!(read(&mut s, |p| p.heard().to_string()), "two again");
    compare!(read(&mut s, |p| p.heard_all().to_string()), "one two three again");

    // The test is made as each event comes: with another pane, others'.
    s.call_with(|p, cx, c| p.set_pane(cx, c, 3));
    s.frame();
    Jobs::asked(s.cx(), 3, "!".to_string());
    Jobs::asked(s.cx(), 2, "?".to_string());
    s.frame();
    compare!(read(&mut s, |p| p.heard().to_string()), "two again!");
});

rdil_test!(HandlerWhen, a_change_handler_takes_one_too, {
    let mut s = screen();
    s.call_with(|p, cx, c| p.set_count(cx, c, 5));
    s.frame();
    compare!(read(&mut s, |p| p.big()), 0);
    s.call_with(|p, cx, c| p.set_count(cx, c, 11));
    s.frame();
    compare!(read(&mut s, |p| p.big()), 1);
    s.call_with(|p, cx, c| p.set_count(cx, c, 3));
    s.frame();
    compare!(read(&mut s, |p| p.big()), 1);
});

rdil_test!(GlobalNativeState, read_properties_follow_refresh, {
    use rdil_test_lang_global_native::engine;
    use rdil_test_lang_global_native::native_probe::Engine;
    engine::reset();
    let mut s = screen();
    Engine::refresh(s.cx());
    s.frame();
    compare!(read(&mut s, |p| p.engine().to_string()), "false 0 [] 3 3 0");

    engine::put(engine::State { running: true, total: 42, last_error: "disk full".to_string(), volume: 3 });
    s.frame();
    compare!(read(&mut s, |p| p.engine().to_string()), "false 0 [] 3 3 0"); // not until refresh()
    let volume_was = Engine::volume_version(s.cx());
    Engine::refresh(s.cx());
    s.frame();
    compare!(read(&mut s, |p| p.engine().to_string()), "true 42 [disk full] 3 3 42");
    compare!(Engine::volume_version(s.cx()), volume_was); // what did not change did not move
});

rdil_test!(GlobalNativeState, a_write_goes_to_the_setter_and_keeps_its_answer, {
    use rdil_test_lang_global_native::engine;
    use rdil_test_lang_global_native::native_probe::Engine;
    engine::reset();
    let mut s = screen();
    Engine::refresh(s.cx());
    s.frame();
    s.call_with(|p, cx, c| p.fn_turn_to(cx, c, &mut NoUp, 7));
    compare!(engine::state().volume, 7);
    compare!(Engine::volume(s.cx()), 7);
    s.call_with(|p, cx, c| p.fn_turn_to(cx, c, &mut NoUp, 50));
    compare!(engine::state().volume, 10);
    compare!(Engine::volume(s.cx()), 10); // the app clamped it
    Engine::set_volume(s.cx(), -4); // Rust through the global: the same
    compare!(Engine::volume(s.cx()), 0);
});

rdil_test_main!();
