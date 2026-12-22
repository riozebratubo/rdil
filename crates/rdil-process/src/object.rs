//! `Process { }`, the declarative face of [`crate::Process`] (DIL's dil_process_object.h).
//!
//! controls/common/process.dil declares it as a `native object` over this class: rdilc
//! keeps one in an `Rc` beside the component holding it, reads its properties through
//! the getters, writes them through the setters, and connects the handlers to the
//! signals. Every signal is raised on the frame thread. The program is killed when the
//! component goes.

#![allow(non_snake_case)]

use crate::{Options, Process};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;

type Slots<A> = RefCell<Vec<Box<dyn Fn(A)>>>;

#[derive(Default)]
struct Signals {
    started: Slots<()>,
    out: Slots<String>,
    err: Slots<String>,
    finished: Slots<i32>,
    error: Slots<String>,
}

fn raise<A: Clone>(s: &Slots<A>, a: A) {
    for f in s.borrow().iter() {
        f(a.clone());
    }
}

#[derive(Default)]
struct Inner {
    opt: RefCell<Options>,
    proc_: RefCell<Process>,
    exit_code: RefCell<i32>,
    error: RefCell<String>,
    sig: Signals,
}

/// The class process.dil names.
pub struct ProcessClient {
    inner: Rc<Inner>,
}

impl Default for ProcessClient {
    fn default() -> ProcessClient {
        let inner = Inner { exit_code: RefCell::new(-1), ..Default::default() };
        ProcessClient { inner: Rc::new(inner) }
    }
}

impl ProcessClient {
    // ---- what the .dil writes ----

    pub fn getProgram(&self) -> String {
        self.inner.opt.borrow().program.clone()
    }
    pub fn setProgram(&self, _cx: &mut Cx, p: String) {
        self.inner.opt.borrow_mut().program = p;
    }
    pub fn getArguments(&self) -> Vec<String> {
        self.inner.opt.borrow().args.clone()
    }
    pub fn setArguments(&self, _cx: &mut Cx, a: Vec<String>) {
        self.inner.opt.borrow_mut().args = a;
    }
    pub fn getWorkingDirectory(&self) -> String {
        self.inner.opt.borrow().cwd.clone()
    }
    pub fn setWorkingDirectory(&self, _cx: &mut Cx, d: String) {
        self.inner.opt.borrow_mut().cwd = d;
    }
    /// standard error down the standard output's pipe (merged channels)
    pub fn getMergeStandardError(&self) -> bool {
        self.inner.opt.borrow().merge_stderr
    }
    pub fn setMergeStandardError(&self, _cx: &mut Cx, on: bool) {
        self.inner.opt.borrow_mut().merge_stderr = on;
    }

    // ---- what it reports ----

    pub fn getRunning(&self) -> bool {
        self.inner.proc_.borrow().running()
    }
    pub fn getProcessId(&self) -> i32 {
        let p = self.inner.proc_.borrow();
        if p.running() { p.pid() as i32 } else { 0 }
    }
    pub fn getExitCode(&self) -> i32 {
        *self.inner.exit_code.borrow()
    }
    pub fn getErrorString(&self) -> String {
        self.inner.error.borrow().clone()
    }

    // ---- what a handler calls ----

    /// Starts `program` with `arguments`; false (and errorOccurred) when it cannot. A
    /// running one is replaced.
    pub fn start(&self, cx: &mut Cx) -> bool {
        let inner = &self.inner;
        inner.proc_.borrow().kill();
        let opt = inner.opt.borrow().clone();
        let p = Process::start(cx, &opt);
        *inner.exit_code.borrow_mut() = -1;
        *inner.error.borrow_mut() = p.error().to_string();
        if !p.valid() {
            let e = p.error().to_string();
            // the old one's handle goes (killed, silenced)
            *inner.proc_.borrow_mut() = p;
            raise(&inner.sig.error, e);
            return false;
        }
        let w = Rc::downgrade(inner);
        p.on_stdout(move |_cx, s| {
            if let Some(i) = w.upgrade() {
                raise(&i.sig.out, s.to_string());
            }
        });
        let w = Rc::downgrade(inner);
        p.on_stderr(move |_cx, s| {
            if let Some(i) = w.upgrade() {
                raise(&i.sig.err, s.to_string());
            }
        });
        let w = Rc::downgrade(inner);
        p.on_exit(move |_cx, code| {
            if let Some(i) = w.upgrade() {
                *i.exit_code.borrow_mut() = code;
                raise(&i.sig.finished, code);
            }
        });
        *inner.proc_.borrow_mut() = p;
        raise(&inner.sig.started, ());
        true
    }

    pub fn startWith(&self, cx: &mut Cx, program: String, arguments: Vec<String>) -> bool {
        {
            let mut o = self.inner.opt.borrow_mut();
            o.program = program;
            o.args = arguments;
        }
        self.start(cx)
    }

    /// "NAME" set to `value` for the next start ("" removes it).
    pub fn setEnv(&self, _cx: &mut Cx, name: String, value: String) {
        let mut o = self.inner.opt.borrow_mut();
        match o.env.iter_mut().find(|e| e.0 == name) {
            Some(e) => e.1 = value,
            None => o.env.push((name, value)),
        }
    }

    pub fn write(&self, _cx: &mut Cx, text: String) -> bool {
        self.inner.proc_.borrow().write(text.as_bytes())
    }

    pub fn closeWriteChannel(&self, _cx: &mut Cx) {
        self.inner.proc_.borrow().close_stdin();
    }

    pub fn kill(&self, _cx: &mut Cx) {
        self.inner.proc_.borrow().kill();
    }

    // ---- signals ----

    pub fn on_started(&self, f: Box<dyn Fn()>) {
        self.inner.sig.started.borrow_mut().push(Box::new(move |()| f()));
    }
    pub fn on_standard_output_received(&self, f: Box<dyn Fn(String)>) {
        self.inner.sig.out.borrow_mut().push(f);
    }
    pub fn on_standard_error_received(&self, f: Box<dyn Fn(String)>) {
        self.inner.sig.err.borrow_mut().push(f);
    }
    pub fn on_finished(&self, f: Box<dyn Fn(i32)>) {
        self.inner.sig.finished.borrow_mut().push(f);
    }
    pub fn on_error_occurred(&self, f: Box<dyn Fn(String)>) {
        self.inner.sig.error.borrow_mut().push(f);
    }
}
