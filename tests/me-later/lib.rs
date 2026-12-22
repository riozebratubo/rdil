//! me_later.dil and the list its native bodies park their callbacks in.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

pub mod app {
    use rdil_ui::Cx;
    use std::cell::RefCell;

    type Parked = Box<dyn FnOnce(&mut Cx)>;

    thread_local! {
        static PARKED: RefCell<Vec<Parked>> = const { RefCell::new(Vec::new()) };
    }

    /// What a network answer would be: a callback run later, with the context only.
    pub fn park(f: Parked) {
        PARKED.with(|p| p.borrow_mut().push(f));
    }

    /// Runs what was parked; how many ran.
    pub fn run_parked(cx: &mut Cx) -> usize {
        let all: Vec<Parked> = PARKED.with(|p| std::mem::take(&mut *p.borrow_mut()));
        let n = all.len();
        for f in all {
            f(cx);
        }
        n
    }
}
