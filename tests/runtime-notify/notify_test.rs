//! DIL's tests/runtime-notify, driven: every Notification.*, SystemToast.* and Work.* builtin
//! of ok_builtins.dil run from its handler, through backends that record what reaches them
//! (what rdil-notify and rdil-work put there at start), and the facts read in bindings
//! following the taps. Without a backend a notification is toasted (DIL's front). The
//! compile-time cases (err_*.dil, ok_shadowed.dil) are cases.ps1's.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-runtime-notify/notify_test

use rdil_test::screen::Screen;
use rdil_test::*;
use rdil_test_runtime_notify::notify_screen::NotifyScreen;
use rdil_ui::generated::NoUp;
use rdil_ui::screen::notify::{self, Channel, Notification, Tap};
use rdil_ui::screen::work;
use std::cell::RefCell;
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

struct Notes(Log, bool);

impl notify::Backend for Notes {
    fn create_channel(&mut self, c: &Channel) {
        self.0.borrow_mut().push(format!("channel {}", c.id));
    }
    fn show(&mut self, n: &Notification) -> i32 {
        self.0.borrow_mut().push(format!("show {}|{}|{}", n.title, n.body, n.payload));
        7
    }
    fn schedule(&mut self, n: &Notification, at: i64, repeat: i64) -> i32 {
        self.0.borrow_mut().push(format!("schedule {}|{} at>0:{} repeat {repeat}", n.title, n.payload, at > 0));
        8
    }
    fn cancel(&mut self, id: i32) {
        self.0.borrow_mut().push(format!("cancel {id}"));
    }
    fn cancel_all(&mut self) {
        self.0.borrow_mut().push("cancel all".into());
    }
    fn permitted(&self) -> bool {
        self.1
    }
    fn request_permission(&mut self) -> Option<&'static str> {
        self.0.borrow_mut().push("request".into());
        None
    }
    fn can_schedule_exact(&self) -> bool {
        true
    }
    fn open_exact_alarm_settings(&mut self) {}
    fn system_toast(&mut self, text: &str, duration: i32) -> bool {
        self.0.borrow_mut().push(format!("system toast {text} {duration}"));
        true
    }
}

struct Jobs(Log);

impl work::Backend for Jobs {
    fn schedule(&mut self, task: &str, data: &str, delay: i64, period: i64) -> bool {
        self.0.borrow_mut().push(format!("work {task}|{data}|{delay}|{period}"));
        true
    }
    fn cancel(&mut self, tag: &str) {
        self.0.borrow_mut().push(format!("work cancel {tag}"));
    }
    fn download(&mut self, url: &str, path: &str, title: &str, by_system: bool) -> i32 {
        self.0.borrow_mut().push(format!("download {url}|{path}|{title}|{by_system}"));
        if by_system { 3 } else { 1 << 30 }
    }
    fn cancel_download(&mut self, id: i32) {
        self.0.borrow_mut().push(format!("cancel download {id}"));
    }
}

rdil_test!(Notify, every_builtin_reaches_the_modules, {
    let log: Log = Rc::default();
    let mut s: Screen<NotifyScreen> = Screen::new();
    notify::set_backend(s.cx(), Some(Box::new(Notes(log.clone(), true))));
    work::set_backend(s.cx(), Some(Box::new(Jobs(log.clone()))));
    s.call_with(|k, cx, c| k.fn_go(cx, c, &mut NoUp));
    let got = log.borrow().clone();
    let want = [
        "system toast hi 0",
        "system toast hi 1",
        "show Title|Body|",
        "show Title|Body|payload",
        "schedule Title| at>0:true repeat 0",
        "schedule Title|p at>0:true repeat 0",
        "schedule Title|p at>0:true repeat 0",
        "cancel 8",
        "cancel all",
        "request",
        "work sync|data|30000|0",
        "work sync||0|900000",
        "work cancel sync",
        "download https://example.com/a.bin|a.bin|A|false",
        "download https://example.com/b.bin|Download/b.bin||true",
        "cancel download 3",
    ];
    compare!(got, want.iter().map(|w| w.to_string()).collect::<Vec<_>>());
    compare!(s.dl(), 3);
    verify!(s.queued());
});

rdil_test!(Notify, the_facts_follow_the_taps_and_the_backend, {
    let log: Log = Rc::default();
    let mut s: Screen<NotifyScreen> = Screen::new();
    s.frames(2);
    verify!(!s.on()); // no backend, no host: not permitted
    notify::set_backend(s.cx(), Some(Box::new(Notes(log.clone(), true))));
    s.frames(2);
    verify!(s.on());
    compare!(s.taps(), 0);
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    notify::deliver(s.cx(), Tap { id: 7, payload: "open:a".into(), source: "local".into() });
    thread_local! {
        static HEARD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    notify::set_tap_hook(s.cx(), Some(|_cx, t| HEARD.with_borrow_mut(|h| h.push(format!("{} {}", t.id, t.payload)))));
    notify::deliver(s.cx(), Tap { id: 8, payload: "open:b".into(), source: "push".into() });
    s.frames(2);
    compare!(s.taps(), 2);
    compare!(std::ops::Deref::deref(&s).tap(), "open:b"); // (Screen has a tap() of its own)
    // the tap before the hook was kept and handed over when it was set
    compare!(HEARD.with_borrow(|h| h.clone()), vec!["7 open:a".to_string(), "8 open:b".to_string()]);
    let _ = seen;
});

rdil_test!(Notify, without_a_module_a_notification_is_toasted, {
    let mut s: Screen<NotifyScreen> = Screen::new();
    s.call_with(|k, cx, c| k.fn_go(cx, c, &mut NoUp));
    // the ids a build without notifications answers, and no schedule
    verify!(s.last_id() == 0);
    compare!(s.dl(), 0);
    verify!(!s.queued());
});

rdil_test_main!();
