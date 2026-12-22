//! Rust listening to signals a .dil declares (D82), and what a .dil connects itself:
//! DIL's tests/runtime-signals/component_signal_test.cpp, against signals_probe.dil.
//! DIL's `card().closed_signal().connect(f)` is `card_handle()` and `on_closed(cx, f)`
//! here; a global's `Hub::toast_signal().connect(f)` is `Hub::on_toast(cx, f)`. What Rust
//! connects runs beside the .dil handlers, and goes when either end does.
//!
//! Not ported: `member_slots_and_receivers_that_go` (a listener is a closure; a Receiver's
//! own case is in signal_test.rs) and the typed half of `spy_and_connect_...` (rdil_test's
//! spy is the reflection one; the typed listener is `on_picked`, checked beside it).

use rdil_test::screen::Screen;
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_runtime_signals::signals_probe::{Hub, SignalsProbe};
use rdil_ui::generated::NoUp;
use std::cell::RefCell;
use std::rc::Rc;

type S = Screen<SignalsProbe>;
type Log = Rc<RefCell<Vec<String>>>;

fn screen() -> S {
    let mut s: S = Screen::with(Default::default());
    s.frame();
    s
}

fn close_card(s: &mut S, why: &str) {
    let why = why.to_string();
    s.call_with(move |p, cx, c| p.fn_close_card(cx, c, &mut NoUp, why));
}

fn pick(s: &mut S, which: i32) {
    s.call_with(move |p, cx, c| p.fn_pick(cx, c, &mut NoUp, which));
}

fn read<R>(s: &mut S, f: impl FnOnce(&SignalsProbe) -> R) -> R {
    let mut out = None;
    s.call_with(|p, _, _| out = Some(f(p)));
    out.unwrap()
}

rdil_test!(ComponentSignal, rust_listeners_beside_the_dil_handler, {
    let mut s = screen();
    let heard: Log = Rc::default();
    let card = read(&mut s, |p| p.card_handle());
    let (h1, h2) = (heard.clone(), heard.clone());
    let mut a = card
        .try_update(s.cx(), move |k, cx| k.on_closed(cx, move |_, (w,)| h1.borrow_mut().push(format!("a{w}"))))
        .unwrap();
    card.try_update(s.cx(), move |k, cx| k.on_closed(cx, move |_, (w,)| h2.borrow_mut().push(format!("b{w}"))));

    close_card(&mut s, "x");
    compare!(read(&mut s, |p| p.outer()), 1); // the outer handler still runs
    compare!(read(&mut s, |p| p.last_why().to_string()), "x");
    compare!(heard.borrow().clone(), vec!["ax".to_string(), "bx".to_string()]);

    a.disconnect();
    close_card(&mut s, "y");
    compare!(read(&mut s, |p| p.outer()), 2);
    compare!(heard.borrow().clone(), vec!["ax".to_string(), "bx".to_string(), "by".to_string()]);
});

rdil_test!(ComponentSignal, spy_and_connect_hear_the_same_emission, {
    let mut s = screen();
    let reflected = s.spy("picked"); // through reflection (hooks)
    let got: Rc<RefCell<Vec<i32>>> = Rc::default();
    let g = got.clone();
    let _c = {
        let mut c = None;
        s.call_with(|p, cx, _| c = Some(p.on_picked(cx, move |_, (w,)| g.borrow_mut().push(*w))));
        c.unwrap()
    };
    pick(&mut s, 7);
    compare!(reflected.count(), 1);
    compare!(got.borrow().clone(), vec![7]);
});

rdil_test!(ComponentSignal, the_instance_going_drops_the_connection, {
    let n = Rc::new(RefCell::new(0));
    let mut c;
    {
        let mut s = screen();
        let m = n.clone();
        c = {
            let mut c = None;
            s.call_with(|p, cx, _| c = Some(p.on_picked(cx, move |_, _| *m.borrow_mut() += 1)));
            c.unwrap()
        };
        verify!(c.connected());
    }
    verify!(!c.connected());
    c.disconnect(); // harmless
    compare!(n.borrow().clone(), 0);
});

rdil_test!(GlobalSignal, rust_hears_it_with_the_connections, {
    let mut s = screen();
    let heard = Rc::new(RefCell::new(String::new()));
    let h = heard.clone();
    let mut c = Hub::on_toast(s.cx(), move |_, (t, level)| h.borrow_mut().push_str(&format!("{t}{level};")));
    // Between frames: held for the next one, as the .dil's handlers are.
    Hub::toast(s.cx(), "hi".into(), 2);
    compare!(heard.borrow().clone(), "");
    s.frame();
    compare!(heard.borrow().clone(), "hi2;");
    compare!(read(&mut s, |p| p.last_toast().to_string()), "hi2");

    // A listener reading only the first argument.
    let h = heard.clone();
    let mut d = Hub::on_toast(s.cx(), move |_, (t, _)| h.borrow_mut().push_str(&format!("[{t}]")));
    Hub::toast(s.cx(), "yo".into(), 1);
    s.frame();
    compare!(heard.borrow().clone(), "hi2;yo1;[yo]");
    c.disconnect();
    d.disconnect();
    Hub::toast(s.cx(), "zz".into(), 3);
    s.frame();
    compare!(heard.borrow().clone(), "hi2;yo1;[yo]");
    compare!(read(&mut s, |p| p.last_toast().to_string()), "zz3"); // the Connections is still there
});

// rdil's own (2026-12-13, an app's pane handshake): the root's handler of one global
// answers with another while the asker, two levels down, is still running; the asker's
// Connections hears the answer before its call returns, as in DIL.
rdil_test!(GlobalSignal, an_answer_from_a_handler_reaches_the_running_asker, {
    let mut s = screen();
    s.call_with(|p, cx, c| p.fn_ask_deep(cx, c, &mut NoUp));
    let holder = read(&mut s, |p| p.asker_holder_handle());
    let asker = holder.read(s.cx()).map(|h| h.asker_handle()).unwrap();
    compare!(asker.read(s.cx()).map(|k| k.answered()), Some(1));
});

rdil_test!(DilConnect, by_id_global_self_and_signal_to_signal, {
    let mut s = screen();
    s.call_with(|p, cx, c| p.fn_wire(cx, c, &mut NoUp));
    s.call_with(|p, cx, c| p.fn_wire(cx, c, &mut NoUp)); // again: connects nothing more

    close_card(&mut s, "z");
    compare!(read(&mut s, |p| p.outer()), 1); // the onClosed: written on the card still runs
    compare!(read(&mut s, |p| p.via_id()), 1);
    compare!(read(&mut s, |p| p.via_sender().to_string()), "z+");
    compare!(read(&mut s, |p| p.relayed_text().to_string()), "z"); // closed -> relayed -> heardRelayed

    pick(&mut s, 3);
    compare!(read(&mut s, |p| p.via_self()), 3); // bare and through root are one connection

    Hub::toast(s.cx(), "t".into(), 5);
    s.frame();
    compare!(read(&mut s, |p| p.via_global()), 5);
    compare!(read(&mut s, |p| p.last_toast().to_string()), "t5"); // beside the Connections

    s.call_with(|p, cx, c| p.fn_unwire(cx, c, &mut NoUp));
    close_card(&mut s, "w");
    pick(&mut s, 3);
    Hub::toast(s.cx(), "u".into(), 5);
    s.frame();
    compare!(read(&mut s, |p| p.via_id()), 1); // disconnected
    compare!(read(&mut s, |p| p.via_sender().to_string()), "w+"); // still connected
    compare!(read(&mut s, |p| p.via_self()), 3);
    compare!(read(&mut s, |p| p.via_global()), 5);
    compare!(read(&mut s, |p| p.relayed_text().to_string()), "zw");
});

rdil_test!(DilConnect, the_receiver_going_drops_a_global_connection, {
    {
        let mut s = screen();
        s.call_with(|p, cx, c| p.fn_wire(cx, c, &mut NoUp));
    }
    // The screen went; a toast now must reach nothing of it.
    let mut t = screen();
    Hub::toast(t.cx(), "x".into(), 1);
    t.frame();
    compare!(read(&mut t, |p| p.via_global()), 0);
    compare!(read(&mut t, |p| p.last_toast().to_string()), "x1");
});

rdil_test!(DilConnect, a_copy_connects_an_instance_of_its_own, {
    let mut s = screen();
    s.frames(6); // each copy's Timer fires once
    compare!(read(&mut s, |p| p.rows_heard()), 2);
});

rdil_test!(DilConnect, an_inner_copy_connects_an_instance_of_its_outer_copy, {
    let mut s = screen();
    s.frames(10); // the inner Timers connect, then each outer card closes once
    compare!(read(&mut s, |p| p.nested_heard()), 2); // three inner copies, one connection per outer card
});


// rdil's own: connecting a function that takes the sender names the declared instance to
// the tree, so the function finds it by its root (what `sender.tag` above needs).
rdil_test!(DilConnect, a_connected_instance_is_found_by_its_root, {
    let mut s = screen();
    s.call_with(|p, cx, c| p.fn_wire(cx, c, &mut NoUp));
    let (root, h) = read(&mut s, |p| (p.card(), p.card_handle()));
    let found = s.cx().tree.instance::<rdil_test_runtime_signals::signals_probe::Card>(Some(root));
    verify!(found == Some(h));
    compare!(h.read(s.cx()).map(|k| k.tag()), Some(7));
});

rdil_test_main!();
