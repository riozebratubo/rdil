//! Converting a total into another currency (DIL's src/rates.h/.cpp, written by hand: the
//! app's own build leaves it out, as DIL's CMakeLists does; the tests use it): the part of
//! Splitter that would talk to a server. The server is behind `Source`, an interface of
//! the app's own, so a test hands the Converter a fake one and never touches the network
//! (docs/TESTING.md, "Things the app talks to").

use rdil_core::signal::Signal;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Where rates come from.
pub trait Source {
    /// Asks for how many units of `code` one unit of the bill's currency buys. `done` is
    /// called later, on the frame thread, exactly once.
    fn fetch(&mut self, cx: &mut Cx, code: &str, done: Box<dyn FnOnce(&mut Cx, bool, f64)>);
}

#[derive(Default)]
struct State {
    cache: BTreeMap<String, f64>,
    busy: bool,
    fetches: i32,
    text: String,
}

pub struct Converter {
    source: Rc<RefCell<dyn Source>>,
    state: Rc<RefCell<State>>,
    /// "12.34 EUR" or an error text, once a conversion is done
    pub on_done: Rc<RefCell<Signal<Cx, String>>>,
}

impl Converter {
    pub fn new(source: Rc<RefCell<dyn Source>>) -> Converter {
        Converter { source, state: Rc::default(), on_done: Rc::new(RefCell::new(Signal::default())) }
    }

    /// Starts converting. A code asked for before answers from the cache, without asking
    /// the Source.
    pub fn convert(&self, cx: &mut Cx, cents: i64, code: &str) {
        let hit = self.state.borrow().cache.get(code).copied();
        if let Some(rate) = hit {
            finish(cx, &self.state, &self.on_done, cents, code, rate);
            return;
        }
        {
            let mut s = self.state.borrow_mut();
            s.busy = true;
            s.fetches += 1;
        }
        let (state, on_done, code_s) = (self.state.clone(), self.on_done.clone(), code.to_string());
        self.source.borrow_mut().fetch(
            cx,
            code,
            Box::new(move |cx, ok, rate| {
                state.borrow_mut().busy = false;
                if !ok || !(rate > 0.0) {
                    let text = format!("no rate for {code_s}");
                    state.borrow_mut().text = text.clone();
                    on_done.borrow_mut().emit(cx, &text);
                    return;
                }
                state.borrow_mut().cache.insert(code_s.clone(), rate);
                finish(cx, &state, &on_done, cents, &code_s, rate);
            }),
        );
    }

    pub fn busy(&self) -> bool {
        self.state.borrow().busy
    }

    pub fn text(&self) -> String {
        self.state.borrow().text.clone()
    }

    pub fn fetches(&self) -> i32 {
        self.state.borrow().fetches
    }
}

fn finish(cx: &mut Cx, state: &RefCell<State>, on_done: &RefCell<Signal<Cx, String>>, cents: i64, code: &str, rate: f64) {
    let converted = (cents as f64 * rate).round() as i64;
    let text = format!("{} {code}", crate::split::format_cents(converted));
    state.borrow_mut().text = text.clone();
    on_done.borrow_mut().emit(cx, &text);
}
