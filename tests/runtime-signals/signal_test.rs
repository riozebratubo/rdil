//! rdil_core::signal, for code: DIL's tests/runtime-signals/signal_test.cpp (dil::Signal),
//! case by case where Rust can say it.
//!
//! Not ported, with why:
//! - `sizes`, `no_allocation_after_warm_up`: DIL's layout and link pool; rdil's is a `Vec`.
//! - `member_functions_and_prefix_arguments`: a listener is a closure here; one that wants
//!   fewer arguments ignores the rest.
//! - `sender_destroyed_by_its_own_listener`, `nested_emit_of_the_same_signal`, and connecting
//!   while emitting: `emit` borrows the signal mutably, so a listener cannot reach it (the
//!   borrow checker refuses what DIL's tests guard against at run time). The .dil-side
//!   listeners (`rdil_ui::signals::hear`) do allow it: component_signal_test.rs.
//! - `signal_to_signal`, `..._target_destroyed`: no forwarding API; a listener emits the
//!   other signal itself.
//! - `emit_from_another_thread_*`: another thread never touches a signal; it posts a closure
//!   that emits (rdil_core::post, tested there).
//! - SignalReview's cases are about DIL's link pool, worker claims and const receivers.

use rdil_core::signal::{Connection, Receiver, ScopedConnection, Signal};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;

type Log = Rc<RefCell<String>>;

fn log() -> Log {
    Rc::new(RefCell::new(String::new()))
}

rdil_test!(Signal, nothing_connected, {
    let mut cx = Cx::new();
    let mut s: Signal<Cx, i32> = Signal::new();
    verify!(!s.connected());
    s.emit(&mut cx, &1); // nobody hears it
});

rdil_test!(Signal, lambdas_in_order_with_small_and_big_captures, {
    let mut cx = Cx::new();
    let mut s: Signal<Cx, (i32, String)> = Signal::new();
    let seen = log();
    s.connect(|_, _| {}); // none
    let o = seen.clone();
    s.connect(move |_, (v, w)| o.borrow_mut().push_str(&format!("{v}{w}")));
    let (a, b) = ("a".repeat(43), "b".to_string());
    let o = seen.clone();
    s.connect(move |_, (v, _)| o.borrow_mut().push_str(&format!("|{v}{b}{}", a.len())));
    s.emit(&mut cx, &(7, "x".into()));
    compare!(seen.borrow().clone(), "7x|7b43");
    s.emit(&mut cx, &(8, "y".into()));
    compare!(seen.borrow().clone(), "7x|7b438y|8b43");
});

rdil_test!(Signal, receiver_going_drops_its_connections, {
    let mut cx = Cx::new();
    let mut s: Signal<Cx, i32> = Signal::new();
    let seen = log();
    {
        let mut p = Receiver::new();
        let o = seen.clone();
        s.connect_receiver(&mut p, move |_, v| o.borrow_mut().push_str(&format!("p#{v};")));
        let o = seen.clone();
        s.connect_receiver(&mut p, move |_, v| o.borrow_mut().push_str(&format!("lam{v};")));
        s.emit(&mut cx, &1);
        compare!(seen.borrow().clone(), "p#1;lam1;");
        verify!(s.connected());
    }
    s.emit(&mut cx, &2);
    verify!(!s.connected());
    compare!(seen.borrow().clone(), "p#1;lam1;");
});

rdil_test!(Signal, connection_disconnect_and_outliving_its_sender, {
    let mut cx = Cx::new();
    let n = Rc::new(RefCell::new(0));
    let mut c: Connection;
    {
        let mut s: Signal<Cx, ()> = Signal::new();
        let m = n.clone();
        c = s.connect(move |_, _| *m.borrow_mut() += 1);
        verify!(c.connected());
        s.emit(&mut cx, &());
        c.disconnect();
        verify!(!c.connected());
        s.emit(&mut cx, &());
        compare!(n.borrow().clone(), 1);
        let m = n.clone();
        c = s.connect(move |_, _| *m.borrow_mut() += 1);
    }
    verify!(!c.connected()); // the signal went: a stale Connection
    c.disconnect(); // harmless
    let mut t: Signal<Cx, ()> = Signal::new();
    let m = n.clone();
    let d = t.connect(move |_, _| *m.borrow_mut() += 10);
    verify!(!c.connected());
    t.emit(&mut cx, &());
    compare!(n.borrow().clone(), 11);
    verify!(d.connected());
});

rdil_test!(Signal, scoped_connection, {
    let mut cx = Cx::new();
    let n = Rc::new(RefCell::new(0));
    let mut s: Signal<Cx, i32> = Signal::new();
    {
        let m = n.clone();
        let _c: ScopedConnection = s.connect(move |_, v| *m.borrow_mut() += v).into();
        s.emit(&mut cx, &2);
    }
    s.emit(&mut cx, &5);
    compare!(n.borrow().clone(), 2);
});

rdil_test!(Signal, disconnect_while_emitting, {
    // DIL's connect_and_disconnect_while_emitting, its disconnecting half: a later
    // listener disconnected by an earlier one is not called, and one disconnecting itself
    // finishes and is not called again.
    let mut cx = Cx::new();
    let mut s: Signal<Cx, ()> = Signal::new();
    let seen = log();
    let b: Rc<RefCell<Connection>> = Rc::default();
    let c: Rc<RefCell<Connection>> = Rc::default();
    let (o, bb) = (seen.clone(), b.clone());
    s.connect(move |_, _| {
        o.borrow_mut().push('a');
        bb.borrow_mut().disconnect(); // not called yet: never is
    });
    let o = seen.clone();
    *b.borrow_mut() = s.connect(move |_, _| o.borrow_mut().push('b'));
    let (o, cc) = (seen.clone(), c.clone());
    *c.borrow_mut() = s.connect(move |_, _| {
        o.borrow_mut().push('c');
        cc.borrow_mut().disconnect(); // itself, while running
    });
    s.emit(&mut cx, &());
    compare!(seen.borrow().clone(), "ac");
    seen.borrow_mut().clear();
    s.emit(&mut cx, &());
    compare!(seen.borrow().clone(), "a");
});

rdil_test!(Signal, receiver_destroyed_by_an_earlier_listener, {
    let mut cx = Cx::new();
    let mut s: Signal<Cx, i32> = Signal::new();
    let seen = log();
    let p: Rc<RefCell<Option<Receiver>>> = Rc::new(RefCell::new(Some(Receiver::new())));
    let q = p.clone();
    s.connect(move |_, _| {
        q.borrow_mut().take(); // the receiver goes
    });
    let o = seen.clone();
    s.connect_receiver(p.borrow_mut().as_mut().unwrap(), move |_, v| o.borrow_mut().push_str(&format!("p#{v};")));
    s.emit(&mut cx, &1);
    compare!(seen.borrow().clone(), "");
    verify!(s.connected()); // the first is still there
});

rdil_test!(Signal, disconnect_all_and_receiver_disconnect_all, {
    let mut cx = Cx::new();
    let mut s: Signal<Cx, i32> = Signal::new();
    let seen = log();
    let mut p = Receiver::new();
    let o = seen.clone();
    s.connect_receiver(&mut p, move |_, v| o.borrow_mut().push_str(&format!("p#{v};")));
    p.disconnect_all();
    s.emit(&mut cx, &1);
    compare!(seen.borrow().clone(), "");
    let n = Rc::new(RefCell::new(0));
    let m = n.clone();
    s.connect(move |_, _| *m.borrow_mut() += 1);
    s.disconnect_all();
    s.emit(&mut cx, &1);
    compare!(n.borrow().clone(), 0);
});

rdil_test!(Signal, queued_runs_at_the_next_frame_with_a_copy, {
    let mut cx = Cx::new();
    rdil_core::post::run_posted(&mut cx);
    let mut s: Signal<Cx, String> = Signal::new();
    let seen = log();
    let o = seen.clone();
    s.connect_queued(move |_, v| o.borrow_mut().push_str(v));
    {
        let tmp = "late".to_string();
        s.emit(&mut cx, &tmp);
    }
    compare!(seen.borrow().clone(), "");
    rdil_core::post::run_posted(&mut cx);
    compare!(seen.borrow().clone(), "late");

    // Disconnected before the frame: not called.
    let o = seen.clone();
    let mut c = s.connect_queued(move |_, v| o.borrow_mut().push_str(&format!("!{v}")));
    s.emit(&mut cx, &"x".to_string());
    c.disconnect();
    rdil_core::post::run_posted(&mut cx);
    compare!(seen.borrow().clone(), "latex");
});

rdil_test_main!();
