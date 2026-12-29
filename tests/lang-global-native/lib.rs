//! DIL's tests/lang-global-native native_probe.dil, compiled by rdilc, and the app's side
//! of it: plain Rust functions the globals call directly.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

/// `global Jobs native "crate::jobs"`: each body-less function is the one of its name
/// here, in snake case, given the context and its parameters.
pub mod jobs {
    use crate::native_probe::{Jobs, Ref};
    use rdil_ui::Cx;
    use std::cell::RefCell;

    thread_local! {
        pub static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub fn cancel(_: &mut Cx, id: i32) {
        LOG.with(|l| l.borrow_mut().push(format!("cancel {id}")));
    }
    pub fn unpin(_: &mut Cx, pin: Ref) {
        LOG.with(|l| l.borrow_mut().push(format!("unpin {}#{}", pin.screen, pin.at)));
    }
    // (the context to write, also where a binding calls: as a controller's method has it)
    pub fn is_pinned(_: &mut Cx, key: String) -> bool {
        key == "a"
    }
    pub fn label(cx: &mut Cx, at: i32) -> String {
        format!("rev {} at {at}", Jobs::revision(cx))
    }
    pub fn resume_cut(_: &mut Cx, id: i32) -> i32 {
        id * 10
    }
}

/// `{name}`: the function as the .dil writes it.
#[allow(non_snake_case)]
pub mod names {
    use rdil_ui::Cx;

    pub fn nextName(_: &mut Cx) -> String {
        "New folder (2)".to_string()
    }
    pub fn copy_all(_: &mut Cx, a: i32, b: i32) -> i32 {
        a + b
    }
}

/// `{snake}` after an object: a method of what `store()` answers.
pub struct Store;

thread_local! {
    static TOTAL: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

impl Store {
    pub fn add(&self, _: &mut rdil_ui::Cx, n: i32) {
        TOTAL.with(|t| t.set(t.get() + n));
    }
    pub fn sum(&self, _: &mut rdil_ui::Cx) -> i32 {
        TOTAL.with(|t| t.get())
    }
    pub fn reset() {
        TOTAL.with(|t| t.set(0));
    }
}

pub fn store() -> Store {
    Store
}

/// A type with associated functions is named as a module is.
pub struct Tools;

impl Tools {
    pub fn twice(_: &mut rdil_ui::Cx, x: i32) -> i32 {
        2 * x
    }
}
