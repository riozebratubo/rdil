//! A control's own function, handed to the runtime to be called back (DECISIONS D59).
//!
//! DIL's controls give the runtime C++ lambdas over a `void*`: a popup's `on_dismiss`, a
//! menu's four hooks, the setter a check group unchecks a button through. Here a control
//! gives a [`Fire`] naming one of its own functions (`self.fire_dil_dismissed()` in a
//! native body: the component's owner number, and [`CALL_BASE`] + which function), and
//! the runtime calls it through whatever [`Dispatch`] it holds at that moment, with the
//! arguments and the answer in a [`Call`].
//!
//! Two dispatchers reach a function:
//!
//! - a frame's own (routing, the tick, layout, painting): the root's `dispatch()`, which
//!   goes down through the handles of the components it holds;
//! - a native body's (`self.with_dispatch(|cx, d| ...)`): the control that is running
//!   cannot be reached through its handle, nor can the components holding it, so the call
//!   climbs to the root as a signal does (D50) and walks down from there with the running
//!   ones along ([`Sent`], [`SIGNAL`]).
//!
//! Known limit, as D13's: a call to a component that is running, sent from another one
//! that the first is not holding (A's handler made B run, and B calls A back), is not
//! delivered -- DIL re-enters A there.

use crate::input::{Args, Dispatch, Fire};
use crate::item::ItemId;
use std::cell::{Cell, RefCell};

/// `Fire::index` of a component's first callable function; the k-th is `CALL_BASE + k`.
/// (Below the animation writers' 0x4000_0000, above every handler index.)
pub const CALL_BASE: u32 = 0x3000_0000;
pub const CALL_END: u32 = 0x4000_0000;

/// The signal a call travels as from inside a running component: its arguments are a
/// [`Sent`].
pub const SIGNAL: u64 = 0xD11C_A115_0000_0059;

/// What a called function is given, and what it answers. The numbers are its bool, int
/// and real parameters in the order written (a bool is 0 or 1); `item` is its handle
/// parameter and `text` its string one, when it has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Call {
    pub n: [f64; 4],
    count: usize,
    pub item: Option<ItemId>,
    pub text: String,
    /// what the function returned (a bool as 0 or 1); 0 when it returns nothing or was
    /// not reached
    pub ret: f64,
    /// ...or the text it returned
    pub ret_text: String,
    /// whether anyone ran it
    pub ran: bool,
}

impl Call {
    pub fn new() -> Call {
        Call::default()
    }

    /// The next number.
    pub fn num(mut self, v: f64) -> Call {
        if self.count < self.n.len() {
            self.n[self.count] = v;
            self.count += 1;
        }
        self
    }

    pub fn flag(self, v: bool) -> Call {
        self.num(if v { 1.0 } else { 0.0 })
    }

    pub fn item(mut self, v: Option<ItemId>) -> Call {
        self.item = v;
        self
    }

    pub fn text(mut self, v: &str) -> Call {
        self.text = v.to_string();
        self
    }

    pub fn ret_bool(&self) -> bool {
        self.ret != 0.0
    }

    pub fn ret_int(&self) -> i32 {
        self.ret as i32
    }
}

/// Calls the function `f` names, now, and gives back the call with its answer. `None` is
/// DIL's null function pointer: nothing is called.
pub fn call(cx: &mut crate::cx::Cx, d: Dispatch<'_>, f: Option<Fire>, a: Call) -> Call {
    let Some(f) = f else { return a };
    let mut args = Args::Call(Box::new(a));
    d(cx, f, &mut args);
    match args {
        Args::Call(a) => *a,
        _ => Call::default(),
    }
}

/// A fire on its way from inside a running component to whoever owns it: the generated
/// `dil_walk` of each component looks at it, and the owner runs it.
pub struct Sent {
    pub f: Fire,
    args: RefCell<Args>,
    done: Cell<bool>,
}

impl Sent {
    pub fn new(f: Fire, args: Args) -> Sent {
        Sent { f, args: RefCell::new(args), done: Cell::new(false) }
    }

    /// Whether its owner was found: nobody else need look.
    pub fn done(&self) -> bool {
        self.done.get()
    }

    /// The owner's: marks it found and lends the arguments for the call.
    pub fn take(&self) -> Args {
        self.done.set(true);
        self.args.replace(Args::None)
    }

    /// ...and what the call left in them.
    pub fn give_back(&self, args: Args) {
        self.args.replace(args);
    }

    /// The sender's, when the walk is over.
    pub fn into_args(self) -> Args {
        self.args.into_inner()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_carries_its_arguments_and_the_answer() {
        let mut cx = crate::cx::Cx::manual();
        let f = Fire { owner: 7, index: CALL_BASE + 2 };
        let mut seen = None;
        let back = call(
            &mut cx,
            &mut |_cx, fr, args| {
                if let Args::Call(a) = args {
                    seen = Some((fr, a.n[0], a.n[1], a.text.clone()));
                    a.ret = 1.0;
                    a.ran = true;
                }
            },
            Some(f),
            Call::new().flag(true).num(3.5).text("x"),
        );
        assert_eq!(seen, Some((f, 1.0, 3.5, "x".to_string())));
        assert!(back.ret_bool() && back.ran);
        // no function: nothing called, the call as it was
        let none = call(&mut cx, &mut |_, _, _| panic!("called"), None, Call::new().num(2.0));
        assert_eq!((none.n[0], none.ran), (2.0, false));
    }

    #[test]
    fn a_sent_fire_is_run_once() {
        let s = Sent::new(Fire { owner: 1, index: CALL_BASE }, Args::Call(Box::new(Call::new().num(4.0))));
        assert!(!s.done());
        let mut a = s.take();
        if let Args::Call(k) = &mut a {
            k.ret = 9.0;
        }
        s.give_back(a);
        assert!(s.done());
        assert!(matches!(s.into_args(), Args::Call(k) if k.ret == 9.0));
    }
}
