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

/// State the app's Rust holds: what a global's `read` properties are. A getter takes the
/// context, as every function a global calls does; `total` is wider than the .dil's int,
/// and the setter clamps.
pub mod engine {
    use rdil_ui::Cx;
    use std::cell::RefCell;

    #[derive(Clone, Default)]
    pub struct State {
        pub running: bool,
        pub total: i64,
        pub last_error: String,
        pub volume: i32,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::new(State { volume: 3, ..State::default() });
    }

    pub fn state() -> State {
        STATE.with(|s| s.borrow().clone())
    }
    pub fn put(state: State) {
        STATE.with(|s| *s.borrow_mut() = state);
    }
    pub fn reset() {
        put(State { volume: 3, ..State::default() });
    }

    pub fn running(_: &mut Cx) -> bool {
        state().running
    }
    pub fn total(_: &mut Cx) -> i64 {
        state().total
    }
    pub fn last_error(_: &mut Cx) -> String {
        state().last_error
    }
    pub fn volume(_: &mut Cx) -> i32 {
        state().volume
    }
    pub fn set_volume(_: &mut Cx, v: i32) {
        STATE.with(|s| s.borrow_mut().volume = v.clamp(0, 10));
    }
}
