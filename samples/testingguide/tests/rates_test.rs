//! Step 3 of docs/TESTING.md: code that waits on something else (DIL's rates_test.cpp).
//! The Converter asks a rates::Source; the test hands it a fake one that answers later,
//! the way a server would, through rdil_core::timer::after -- and then turns the loop with
//! try_compare! / wait_until until the answer has arrived.
//!
//! DIL's loop is the process's; rdil's timers are a context's, so the test keeps one
//! context and its pump moves that context's clock on by 5 ms a round (virtual time, as
//! DIL's test loop has).

use rdil_test::{Spy, compare, rdil_test, try_compare, verify};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use testingguide_tests::rates::{Converter, Source};

thread_local! {
    static CX: RefCell<Option<Cx>> = const { RefCell::new(None) };
}

fn with_cx<R>(f: impl FnOnce(&mut Cx) -> R) -> R {
    CX.with_borrow_mut(|c| f(c.get_or_insert_with(Cx::manual)))
}

/// One round of the loop: 5 ms later, and what is due then run.
fn pump() {
    with_cx(|cx| {
        let now = rdil_core::timer::TimerHost::now_ms(cx) + 5.0;
        cx.set_now(now);
        rdil_core::timer::run_due_timers(cx);
    });
}

/// A fresh context for each test, its loop the one wait_until turns.
fn start() {
    CX.with_borrow_mut(|c| *c = Some(Cx::manual()));
    rdil_test::set_pump(Some(pump));
}

/// The fake: a table of rates, an answer after `delay_ms`, and a record of what it was
/// asked. Nothing here knows about HTTP.
struct FakeSource {
    table: BTreeMap<String, f64>,
    delay_ms: f64,
    asked: Vec<String>,
}

impl Default for FakeSource {
    fn default() -> FakeSource {
        FakeSource { table: [("EUR".to_string(), 0.9), ("JPY".to_string(), 150.0)].into(), delay_ms: 20.0, asked: Vec::new() }
    }
}

impl Source for FakeSource {
    fn fetch(&mut self, cx: &mut Cx, code: &str, done: Box<dyn FnOnce(&mut Cx, bool, f64)>) {
        self.asked.push(code.to_string());
        let rate = self.table.get(code).copied();
        let mut done = Some(done);
        rdil_core::timer::after(cx, self.delay_ms, move |cx| {
            if let Some(d) = done.take() {
                d(cx, rate.is_some(), rate.unwrap_or(0.0));
            }
        });
    }
}

fn converter() -> (Rc<RefCell<FakeSource>>, Converter) {
    let source = Rc::new(RefCell::new(FakeSource::default()));
    let conv = Converter::new(source.clone());
    (source, conv)
}

rdil_test!(Rates, converts_once_the_answer_arrives, {
    start();
    let (source, conv) = converter();
    with_cx(|cx| conv.convert(cx, 1000, "EUR"));

    verify!(conv.busy()); // asked, not answered: the answer is 20 ms away
    compare!(conv.text(), String::new());
    try_compare!(conv.text(), "9.00 EUR".to_string()); // pumps the timers until it holds (5 s cap)
    verify!(!conv.busy());
    compare!(source.borrow().asked, vec!["EUR".to_string()]);
});

rdil_test!(Rates, a_second_conversion_uses_the_cache, {
    start();
    let (_source, conv) = converter();
    with_cx(|cx| conv.convert(cx, 1000, "JPY"));
    verify!(rdil_test::wait_until(|| !conv.busy(), 1000));
    with_cx(|cx| conv.convert(cx, 200, "JPY"));
    compare!(conv.text(), "300.00 JPY".to_string()); // at once: no fetch, no wait
    compare!(conv.fetches(), 1);
});

rdil_test!(Rates, an_unknown_currency_says_so, {
    start();
    let (_source, conv) = converter();
    with_cx(|cx| conv.convert(cx, 1000, "XYZ"));
    try_compare!(conv.text(), "no rate for XYZ".to_string());
    verify!(!conv.busy());
});

rdil_test!(Rates, on_done_fires_once_per_conversion, {
    start();
    let (_source, conv) = converter();
    let spy = Spy::new(&mut *conv.on_done.borrow_mut());
    with_cx(|cx| conv.convert(cx, 500, "EUR"));
    compare!(spy.count(), 0);
    verify!(spy.wait(1000)); // pumps until the next emission
    compare!(spy.count(), 1);
    compare!(spy.at(0), "4.50 EUR".to_string());
});

fn main() {
    let failed = rdil_test::main();
    // the context goes while everything it reaches is still there (a thread-local
    // dropped at exit would outlive the runtime's own)
    CX.with_borrow_mut(|c| drop(c.take()));
    std::process::exit(failed);
}
