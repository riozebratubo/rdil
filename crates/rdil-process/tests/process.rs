//! DIL's process/test/process_test.cpp, against rdil-process: a real child program
//! (tests/child) started, fed and heard, its callbacks run by pumping the context's posted
//! tasks as a frame would.

use rdil_process::{Options, Process, find_program, run};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

fn child(args: &[&str]) -> Options {
    Options { program: env!("CARGO_BIN_EXE_rdil-process-child").to_string(), args: args.iter().map(|s| s.to_string()).collect(), ..Default::default() }
}

#[derive(Default)]
struct Heard {
    out: String,
    err: String,
    code: Option<i32>,
}

struct Run {
    cx: Cx,
    p: Process,
    h: Rc<RefCell<Heard>>,
}

impl Run {
    fn new(o: Options) -> Run {
        let mut cx = Cx::new();
        let p = Process::start(&mut cx, &o);
        let h = Rc::new(RefCell::new(Heard::default()));
        let (a, b, c) = (h.clone(), h.clone(), h.clone());
        p.on_stdout(move |_, s| a.borrow_mut().out.push_str(s));
        p.on_stderr(move |_, s| b.borrow_mut().err.push_str(s));
        p.on_exit(move |_, code| c.borrow_mut().code = Some(code));
        Run { cx, p, h }
    }

    /// Pumps until `f` holds, `ms` at most.
    fn until(&mut self, ms: u64, f: impl Fn(&Heard) -> bool) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            rdil_core::post::run_posted(&mut self.cx);
            if f(&self.h.borrow()) {
                return true;
            }
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn finish(&mut self, ms: u64) -> bool {
        self.until(ms, |h| h.code.is_some())
    }

    fn code(&self) -> Option<i32> {
        self.h.borrow().code
    }
}

#[test]
fn echo_round_trip() {
    let mut r = Run::new(child(&["echo"]));
    assert!(r.p.valid(), "{}", r.p.error());
    assert!(r.p.running());
    assert!(r.p.write(b"hello\n"));
    assert!(r.until(5000, |h| h.out == "hello\n"));
    r.p.close_stdin();
    assert!(r.finish(5000));
    assert_eq!(r.code(), Some(0));
    assert!(!r.p.running(), "not running once on_exit came");
    assert_eq!(r.p.exit_code(), 0);
}

#[test]
fn large_output_arrives_whole_and_before_exit() {
    let mut r = Run::new(child(&["lines", "200000"]));
    let seen_at_exit = Rc::new(RefCell::new(0usize));
    let (h, s) = (r.h.clone(), seen_at_exit.clone());
    r.p.on_exit(move |_, code| {
        *s.borrow_mut() = h.borrow().out.len();
        h.borrow_mut().code = Some(code);
    });
    assert!(r.finish(20000));
    let want: usize = (0..200000).map(|i| format!("line {i}\n").len()).sum();
    assert_eq!(r.h.borrow().out.len(), want);
    assert_eq!(*seen_at_exit.borrow(), want, "every byte before the exit");
}

#[test]
fn exit_codes() {
    for c in [0, 7, 255] {
        let mut r = Run::new(child(&["exit", &c.to_string()]));
        assert!(r.finish(5000));
        assert_eq!(r.code(), Some(c));
    }
}

#[test]
fn stdout_and_stderr_apart_and_merged() {
    let mut r = Run::new(child(&["both"]));
    assert!(r.finish(5000));
    assert_eq!(r.h.borrow().out, "out\nout\nout\n");
    assert_eq!(r.h.borrow().err, "err\nerr\nerr\n");
    let mut m = Run::new(Options { merge_stderr: true, ..child(&["both"]) });
    assert!(m.finish(5000));
    assert_eq!(m.h.borrow().out, "out\nerr\nout\nerr\nout\nerr\n", "as written");
    assert_eq!(m.h.borrow().err, "");
}

#[test]
fn kill_ends_it_and_still_reports() {
    let mut r = Run::new(child(&["sleep", "30000"]));
    assert!(r.p.valid());
    assert!(!r.until(200, |h| h.code.is_some()));
    r.p.kill();
    assert!(r.finish(5000));
    assert_ne!(r.code(), Some(3), "it did not get to the end of its sleep");
    assert!(!r.p.running());
}

#[test]
fn exit_is_reported_while_a_grandchild_holds_the_pipes() {
    let t0 = Instant::now();
    let mut r = Run::new(child(&["orphan", "8000"]));
    assert!(r.p.valid(), "{}", r.p.error());
    assert!(r.finish(6000));
    assert_eq!(r.code(), Some(0));
    assert_eq!(r.h.borrow().out.replace("\r\n", "\n"), "parent done\n");
    assert!(t0.elapsed() < Duration::from_secs(4), "on_exit waited for the grandchild");
}

#[test]
fn exit_is_reported_while_a_grandchild_keeps_writing() {
    let t0 = Instant::now();
    let mut r = Run::new(child(&["orphan-chatter", "8000"]));
    assert!(r.finish(6000));
    assert_eq!(r.code(), Some(0));
    assert!(r.h.borrow().out.contains("parent done"));
    assert!(t0.elapsed() < Duration::from_secs(4), "on_exit waited for the grandchild's writing to end");
}

#[test]
fn write_is_refused_once_it_has_exited() {
    let mut r = Run::new(child(&["exit", "0"]));
    assert!(r.finish(5000));
    assert!(!r.p.write(b"too late"));
}

#[test]
fn a_child_that_never_reads_stdin_does_not_block_writes() {
    let mut r = Run::new(child(&["sleep", "1500"]));
    let mb = vec![b'x'; 1 << 20];
    let t = Instant::now();
    for _ in 0..16 {
        assert!(r.p.write(&mb));
    }
    assert!(t.elapsed() < Duration::from_millis(500), "every write returns at once");
    assert!(r.finish(10000));
    assert_eq!(r.code(), Some(3));
}

#[test]
fn dropping_the_handle_kills_and_silences() {
    let mut cx = Cx::new();
    let heard = Rc::new(RefCell::new(false));
    let pid;
    {
        let p = Process::start(&mut cx, &child(&["sleep", "60000"]));
        assert!(p.valid());
        pid = p.pid();
        let h = heard.clone();
        p.on_exit(move |_, _| *h.borrow_mut() = true);
    }
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        rdil_core::post::run_posted(&mut cx);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!*heard.borrow(), "no callback after the handle went");
    assert!(!alive(pid), "killed");
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    out.contains(&pid.to_string())
}

/// Signal 0 asks whether it exists (the Mac has no /proc).
#[cfg(unix)]
fn alive(pid: u32) -> bool {
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    // SAFETY: signal 0 is a question; nothing is sent.
    unsafe { kill(pid as i32, 0) == 0 }
}

#[test]
fn run_waits_and_collects() {
    let r = run(&child(&["both"]), 5000, true);
    assert!(r.started && !r.timed_out);
    assert_eq!(r.exit_code, 0);
    assert_eq!(r.output.matches("out\n").count(), 3);
    assert_eq!(r.output.matches("err\n").count(), 3);
}

#[test]
fn run_kills_on_timeout() {
    let t = Instant::now();
    let r = run(&child(&["sleep", "30000"]), 300, true);
    assert!(r.started && r.timed_out);
    assert_ne!(r.exit_code, 3);
    assert_ne!(r.exit_code, -1, "the kill was heard");
    assert!(t.elapsed() < Duration::from_secs(5));
}

#[test]
fn run_walks_away_on_timeout_when_asked() {
    let r = run(&child(&["sleep", "1500"]), 200, false);
    assert!(r.timed_out);
    assert_eq!(r.exit_code, -1, "still running");
}

#[test]
fn detach_lets_it_live_and_silences_it() {
    let mut cx = Cx::new();
    let heard = Rc::new(RefCell::new(false));
    let mut p = Process::start(&mut cx, &Options { kill_with_parent: false, ..child(&["sleep", "800"]) });
    let pid = p.pid();
    let h = heard.clone();
    p.on_exit(move |_, _| *h.borrow_mut() = true);
    p.detach();
    drop(p);
    std::thread::sleep(Duration::from_millis(200));
    assert!(alive(pid), "lives on");
    let end = Instant::now() + Duration::from_millis(2000);
    while Instant::now() < end {
        rdil_core::post::run_posted(&mut cx);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!*heard.borrow());
}

#[test]
fn wait_for_exit_blocks_until_it_ends() {
    let mut r = Run::new(child(&["sleep", "300"]));
    assert!(!r.p.wait_for_exit(50));
    assert!(r.p.wait_for_exit(5000));
    assert!(r.finish(2000), "on_exit still comes");
}

#[test]
fn find_program_finds_and_misses() {
    #[cfg(windows)]
    {
        let cmd = find_program("cmd");
        assert!(cmd.to_ascii_lowercase().ends_with("\\cmd.exe"), "{cmd}");
        assert_eq!(find_program("cmd.exe").to_ascii_lowercase(), cmd.to_ascii_lowercase());
    }
    assert_eq!(find_program("rdil-no-such-program-here"), "");
    let me = env!("CARGO_BIN_EXE_rdil-process-child");
    assert_eq!(find_program(me), me);
}

#[test]
fn environment_and_working_directory() {
    let mut o = child(&["env", "RDIL_PROCESS_TEST_VAR"]);
    o.env.push(("RDIL_PROCESS_TEST_VAR".into(), "forty two".into()));
    assert_eq!(run(&o, 5000, true).output, "forty two");
    // SAFETY-free: a variable set in this process, removed for the child
    let mut o = child(&["env", "PATH"]);
    o.env.push(("PATH".into(), String::new()));
    assert_eq!(run(&o, 5000, true).output, "<unset>");
    let dir = std::env::temp_dir();
    let o = Options { cwd: dir.to_string_lossy().into_owned(), ..child(&["cwd"]) };
    let got = run(&o, 5000, true).output;
    assert_eq!(std::fs::canonicalize(&got).ok(), std::fs::canonicalize(&dir).ok(), "{got}");
}

#[test]
fn arguments_arrive_as_given() {
    let args = ["args", "plain", "two words", "", "quote\"inside", "trail\\", "C:\\a b\\", "ünïcødé"];
    let r = run(&child(&args), 5000, true);
    let want: String = args[1..].iter().map(|a| format!("[{a}]\n")).collect();
    assert_eq!(r.output.replace("\r\n", "\n"), want);
}

#[test]
fn a_program_that_will_not_start() {
    let mut cx = Cx::new();
    let p = Process::start(&mut cx, &Options { program: "rdil-no-such-program-here".into(), ..Default::default() });
    assert!(!p.valid());
    assert!(p.error().contains("rdil-no-such-program-here"), "{}", p.error());
    let r = run(&Options { program: "rdil-no-such-program-here".into(), ..Default::default() }, 1000, true);
    assert!(!r.started && !r.error.is_empty());
}

/// A script that echoes its first argument as cmd.exe hands it over (%1 keeps quotes).
#[cfg(windows)]
fn echo_script(name: &str) -> String {
    let p = std::env::temp_dir().join(format!("rdil_process_test_{name}_{}.cmd", std::process::id()));
    std::fs::write(&p, "@echo [%1]\r\n").unwrap();
    p.to_string_lossy().into_owned()
}

// cmd.exe reads `"`, `%` and line breaks by rules no quoting undoes: refused; a plain
// argument still goes through.
#[cfg(windows)]
#[test]
fn a_batch_file_refuses_what_cmd_would_run() {
    let bat = echo_script("echo");
    for bad in ["x\" & echo INJECTED & \"", "%PATH%", "two\nlines"] {
        let mut cx = Cx::new();
        let p = Process::start(&mut cx, &Options { program: bat.clone(), args: vec![bad.into()], ..Default::default() });
        assert!(!p.valid(), "refused: {bad}");
        assert!(p.error().contains("batch file"), "{}", p.error());
    }
    // inside quotes, & is text to cmd.exe
    let r = run(&Options { program: bat.clone(), args: vec!["plain & simple".into()], ..Default::default() }, 5000, true);
    assert!(r.output.contains("[\"plain & simple\"]"), "{}", r.output);
    assert!(!r.output.contains("INJECTED"));
    let _ = std::fs::remove_file(&bat);
}

// A bare `&`, `|`, `<`, `>` or `^` is cmd.exe's own: a batch file's arguments are all
// quoted, where those are text.
#[cfg(windows)]
#[test]
fn a_batch_file_gets_its_arguments_quoted() {
    let bat = echo_script("quote");
    for arg in ["x&echo INJECTED", "x|echo INJECTED", "x>nul", "x^&y", "plain"] {
        let r = run(&Options { program: bat.clone(), args: vec![arg.into()], ..Default::default() }, 5000, true);
        assert!(r.output.contains(&format!("[\"{arg}\"]")), "{arg} -> {}", r.output);
    }
    let _ = std::fs::remove_file(&bat);
}

#[test]
fn the_element_runs_a_program() {
    use rdil_process::object::ProcessClient;
    let mut cx = Cx::new();
    let el = ProcessClient::default();
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let l = log.clone();
    el.on_started(Box::new(move || l.borrow_mut().push("started".into())));
    let l = log.clone();
    el.on_standard_output_received(Box::new(move |s| l.borrow_mut().push(format!("out {}", s.trim_end()))));
    let l = log.clone();
    el.on_finished(Box::new(move |c| l.borrow_mut().push(format!("finished {c}"))));
    let l = log.clone();
    el.on_error_occurred(Box::new(move |e| l.borrow_mut().push(format!("error {}", !e.is_empty()))));
    el.setEnv(&mut cx, "RDIL_X".into(), "seven".into());
    assert!(el.startWith(&mut cx, env!("CARGO_BIN_EXE_rdil-process-child").into(), vec!["env".into(), "RDIL_X".into()]));
    assert!(el.getRunning() && el.getProcessId() > 0);
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end && !log.borrow().iter().any(|l| l.starts_with("finished")) {
        rdil_core::post::run_posted(&mut cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*log.borrow(), vec!["started", "out seven", "finished 0"]);
    assert_eq!(el.getExitCode(), 0);
    assert!(!el.getRunning());
    assert!(!el.startWith(&mut cx, "rdil-no-such-program-here".into(), Vec::new()));
    assert_eq!(log.borrow().last().map(String::as_str), Some("error true"));
    assert!(!el.getErrorString().is_empty());
}
