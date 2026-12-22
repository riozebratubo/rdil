//! The runner and the checks' reporting (DIL's `dil_test.cpp`). The text output keeps
//! The usual layout (PASS / FAIL! / SKIP / XFAIL / XPASS / QWARN lines, `Loc: [file(line)]`,
//! `Totals:`), so the same scripts and eyes read DIL's and rdil's; JUnit XML, TAP and JSON
//! are written beside it for machines.

use crate::registry::{self, TestDesc, TestKind};
use crate::show::{quote, show_f64};
use rdil_core::log::{self, Level};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::sync::Mutex;
use std::time::Instant;

pub const VERSION: &str = "1.0";

/// Where a check is in the source.
#[derive(Clone, Copy, Debug)]
pub struct Loc {
    pub file: &'static str,
    pub line: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome {
    Pass,
    Fail,
    Skip,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Fail,
    XFail,
    XPass,
    Skip,
    Log,
    Info,
}

impl Kind {
    fn json(self) -> &'static str {
        match self {
            Kind::Fail => "fail",
            Kind::XFail => "xfail",
            Kind::XPass => "xpass",
            Kind::Skip => "skip",
            Kind::Log => "log",
            Kind::Info => "info",
        }
    }
}

#[derive(Clone, Debug)]
struct Message {
    kind: Kind,
    text: String,
    file: String,
    line: u32,
}

#[derive(Clone, Debug, Default)]
struct Result {
    suite: String,
    name: String,
    tag: String,
    file: String,
    line: u32,
    outcome: Option<Outcome>,
    ms: f64,
    messages: Vec<Message>,
    bench: bool,
    bench_ns: f64,
    bench_iters: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Format {
    Txt,
    JUnit,
    Tap,
    Json,
}

#[derive(Clone, Debug)]
struct Options {
    include: Vec<String>,
    exclude: Vec<String>,
    outputs: Vec<(Format, String)>,
    list_functions: bool,
    list_datatags: bool,
    verbosity: i32,
    repeat: u32,
    shuffle: bool,
    seed: Option<u64>,
    max_warnings: u32,
    iterations: u64,
    median: u32,
    minimum_total_ms: f64,
    update_goldens: bool,
    layout_check: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            include: vec![],
            exclude: vec![],
            outputs: vec![],
            list_functions: false,
            list_datatags: false,
            verbosity: 0,
            repeat: 1,
            shuffle: false,
            seed: None,
            max_warnings: 2000,
            iterations: 0,
            median: 5,
            minimum_total_ms: 20.0,
            update_goldens: false,
            layout_check: false,
        }
    }
}

#[derive(Clone, Debug)]
struct ExpectFail {
    row: String,
    why: String,
    abort: bool,
}

#[derive(Clone, Debug)]
struct ExpectLog {
    level: Level,
    pattern: String,
    re: Option<rdil_regex::Regex>,
    at: Loc,
    met: bool,
}

#[derive(Default)]
struct State {
    opt: Options,
    program: String,
    txt: Vec<Sink>,
    stdout_txt: bool,
    // what is running
    cur: Option<Result>,
    suite: String,
    func: String,
    row: String,
    failed: bool,
    skipped: bool,
    fail_on_warning: bool,
    xfail: Option<ExpectFail>,
    expect_logs: Vec<ExpectLog>,
    warnings_printed: u32,
    warnings_capped: bool,
    // totals
    results: Vec<Result>,
    passed: u32,
    failed_count: u32,
    skipped_count: u32,
}

enum Sink {
    Stdout,
    File(File),
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|p| p.into_inner());
    let s = g.get_or_insert_with(|| State { stdout_txt: true, program: "tests".into(), ..Default::default() });
    f(s)
}

fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

impl State {
    fn display_name(&self) -> String {
        format!("{}::{}({})", self.suite, self.func, self.row)
    }

    fn txt(&mut self, text: &str) {
        for s in &mut self.txt {
            match s {
                Sink::Stdout => {
                    let mut o = std::io::stdout().lock();
                    let _ = o.write_all(text.as_bytes());
                    let _ = o.flush();
                }
                Sink::File(f) => {
                    let _ = f.write_all(text.as_bytes());
                    let _ = f.flush();
                }
            }
        }
    }

    fn record(&mut self, kind: Kind, text: &str, at: Loc) {
        if let Some(r) = self.cur.as_mut() {
            r.messages.push(Message { kind, text: text.into(), file: at.file.into(), line: at.line });
        }
    }

    fn report_failure(&mut self, text: &str, at: Loc, xpass: bool) {
        self.failed = true;
        self.record(if xpass { Kind::XPass } else { Kind::Fail }, text, at);
        let prefix = if xpass { "XPASS  : " } else { "FAIL!  : " };
        let line = format!("{prefix}{} {text}\n{}", self.display_name(), loc_line(at));
        self.txt(&line);
    }

    fn finish_check(&mut self, ok: bool, fail_text: &str, pass_text: &str, at: Loc) -> bool {
        if let Some(xf) = self.xfail.clone()
            && (xf.row.is_empty() || xf.row == self.row)
        {
            self.xfail = None;
            if !ok {
                self.record(Kind::XFail, &xf.why, at);
                if self.opt.verbosity >= 0 {
                    let line = format!("XFAIL  : {} {}\n{}", self.display_name(), xf.why, loc_line(at));
                    self.txt(&line);
                }
                return !xf.abort;
            }
            self.report_failure(&format!("{pass_text} returned TRUE unexpectedly. ({})", xf.why), at, true);
            return false;
        }
        if !ok {
            self.report_failure(fail_text, at, false);
            return false;
        }
        if self.opt.verbosity >= 2 {
            let line = format!("INFO   : {} {pass_text}\n{}", self.display_name(), loc_line(at));
            self.txt(&line);
        }
        true
    }
}

fn loc_line(at: Loc) -> String {
    format!("   Loc: [{}({})]\n", base_name(at.file), at.line)
}

fn two_lines(la: &str, ea: &str, va: &str, lb: &str, eb: &str, vb: &str) -> String {
    let a = format!("{la} ({ea})");
    let b = format!("{lb} ({eb})");
    let w = a.chars().count().max(b.chars().count());
    format!("\n   {a:<w$}: {va}\n   {b:<w$}: {vb}")
}

// ---- what the checks call ----------------------------------------------------

/// true once the running test has failed.
pub fn failed() -> bool {
    with(|s| s.failed)
}

/// true once the running test has called `skip!`.
pub fn skipped() -> bool {
    with(|s| s.skipped)
}

/// `-update-goldens` was given.
pub fn update_goldens() -> bool {
    with(|s| s.opt.update_goldens)
}

/// `-layout-check` was given, or `RDIL_LAYOUT_CHECK=1` is set.
pub fn layout_check_requested() -> bool {
    with(|s| s.opt.layout_check) || std::env::var("RDIL_LAYOUT_CHECK").is_ok_and(|v| v == "1")
}

/// Names the data row the checks that follow are in.
pub fn set_row(tag: &str) {
    with(|s| s.row = tag.into());
}

/// Makes a warning or error logged by the running suite fail its test.
pub fn fail_on_warning(on: bool) {
    with(|s| s.fail_on_warning = on);
}

#[doc(hidden)]
pub fn quiet_pass() -> bool {
    with(|s| s.xfail.is_none() && s.opt.verbosity < 2)
}

#[doc(hidden)]
pub fn verify(ok: bool, text: &str, msg: Option<&str>, at: Loc) -> bool {
    if ok && quiet_pass() {
        return true;
    }
    let q = format!("'{text}'");
    with(|s| s.finish_check(ok, &format!("{q} returned FALSE. ({})", msg.unwrap_or("")), &q, at))
}

#[doc(hidden)]
pub fn compared(ok: bool, ta: &str, tb: &str, a: &str, b: &str, at: Loc) -> bool {
    with(|s| {
        s.finish_check(
            ok,
            &format!("Compared values are not the same{}", two_lines("Actual  ", ta, a, "Expected", tb, b)),
            &format!("COMPARE({ta}, {tb})"),
            at,
        )
    })
}

#[doc(hidden)]
pub fn ordered(ok: bool, words: &str, ta: &str, tb: &str, a: &str, b: &str, at: Loc) -> bool {
    with(|s| {
        s.finish_check(
            ok,
            &format!(
                "The computed value is expected to be {words} the baseline, but is not{}",
                two_lines("Computed", ta, a, "Baseline", tb, b)
            ),
            &format!("COMPARE {words} ({ta}, {tb})"),
            at,
        )
    })
}

#[doc(hidden)]
pub fn compared_near(ok: bool, ta: &str, tb: &str, a: &str, b: &str, eps: f64, at: Loc) -> bool {
    let e = show_f64(eps);
    with(|s| {
        s.finish_check(
            ok,
            &format!("Compared values differ by more than {e}{}", two_lines("Actual  ", ta, a, "Expected", tb, b)),
            &format!("COMPARE_NEAR({ta}, {tb}, {e})"),
            at,
        )
    })
}

#[doc(hidden)]
pub fn fail(msg: &str, at: Loc) {
    with(|s| s.report_failure(msg, at, false));
}

#[doc(hidden)]
pub fn note(text: &str, at: Loc) {
    with(|s| {
        s.record(Kind::Info, text, at);
        if s.opt.verbosity >= 0 {
            let line = format!("INFO   : {} {text}\n{}", s.display_name(), loc_line(at));
            s.txt(&line);
        }
    });
}

#[doc(hidden)]
pub fn skip(why: &str, at: Loc) {
    with(|s| {
        s.skipped = true;
        s.record(Kind::Skip, why, at);
        if s.opt.verbosity >= 0 && !s.failed {
            let line = format!("SKIP   : {} {why}\n{}", s.display_name(), loc_line(at));
            s.txt(&line);
        }
    });
}

#[doc(hidden)]
pub fn expect_fail(row: &str, why: &str, abort: bool, _at: Loc) {
    with(|s| s.xfail = Some(ExpectFail { row: row.into(), why: why.into(), abort }));
}

/// `regex`: the pattern is a regular expression (JavaScript's syntax, rdil-regex)
/// searched anywhere in the line; otherwise the whole text must be the line.
#[doc(hidden)]
pub fn expect_log(level: Level, pattern: &str, regex: bool, at: Loc) {
    let re = if regex {
        let r = rdil_regex::Regex::new(pattern, "");
        if !r.is_valid() {
            with(|s| {
                s.report_failure(
                    &format!("expect_log!'s pattern is not a regular expression: {}", quote(pattern)),
                    at,
                    false,
                )
            });
            return;
        }
        Some(r)
    } else {
        None
    };
    with(|s| s.expect_logs.push(ExpectLog { level, pattern: pattern.into(), re, at, met: false }));
}

fn level_prefix(l: Level) -> &'static str {
    match l {
        Level::Debug => "QDEBUG : ",
        Level::Info => "QINFO  : ",
        Level::Warning => "QWARN  : ",
        Level::Error => "QCRITICAL: ",
    }
}

fn level_word(l: Level) -> &'static str {
    match l {
        Level::Debug => "a debug message",
        Level::Info => "an info message",
        Level::Warning => "a warning",
        Level::Error => "an error",
    }
}

fn on_log(level: Level, tag: &str, text: &str) -> bool {
    with(|s| {
        for e in &mut s.expect_logs {
            if e.met || e.level != level {
                continue;
            }
            let hit = match &e.re { Some(r) => r.search(text) >= 0, None => text == e.pattern };
            if hit {
                e.met = true;
                return true;
            }
        }
        let line = format!("{tag}: {text}");
        if let Some(r) = s.cur.as_mut() {
            r.messages.push(Message { kind: Kind::Log, text: format!("{}{line}", level_prefix(level)), file: String::new(), line: 0 });
        }
        if s.cur.is_some() && s.fail_on_warning && level >= Level::Warning {
            let (file, l) = s.cur.as_ref().map(|r| (r.file.clone(), r.line)).unwrap_or_default();
            let at = Loc { file: leak(file), line: l };
            s.report_failure(&format!("Received {} that resulted in a failure:\n   {line}", level_word(level)), at, false);
            return true;
        }
        if s.opt.verbosity < 0 {
            return true;
        }
        if s.opt.max_warnings > 0 && s.warnings_printed >= s.opt.max_warnings {
            if !s.warnings_capped {
                s.warnings_capped = true;
                let who = if s.cur.is_some() { format!("{} ", s.display_name()) } else { String::new() };
                s.txt(&format!("QSYSTEM: {who}Maximum amount of warnings exceeded. Use -maxwarnings to override.\n"));
            }
            return true;
        }
        s.warnings_printed += 1;
        let who = if s.cur.is_some() { format!("{} ", s.display_name()) } else { String::new() };
        let out = format!("{}{who}{line}\n", level_prefix(level));
        s.txt(&out);
        true
    })
}

/// File names of tests are `&'static str`; one that came back from a `Result` is leaked
/// once (a failure's location, a handful per run).
fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

// ---- benchmarks -----------------------------------------------------------------

/// `bench_loop!`'s state: grows the iteration count until one sample takes long enough
/// to time (`-minimumtotal`, 20 ms), then takes `-median` samples (5) and reports the
/// median time per iteration.
#[derive(Debug)]
pub struct BenchLoop {
    at: Loc,
    per_sample: u64,
    left: u64,
    calibrating: bool,
    done: bool,
    samples_wanted: usize,
    min_total_ns: f64,
    started: Instant,
    ns_per_iter: Vec<f64>,
}

impl BenchLoop {
    pub fn new(at: Loc) -> Self {
        let (median, min_ms, iterations) = with(|s| (s.opt.median, s.opt.minimum_total_ms, s.opt.iterations));
        let (per_sample, calibrating) = if iterations > 0 { (iterations, false) } else { (1, true) };
        BenchLoop {
            at,
            per_sample,
            left: per_sample,
            calibrating,
            done: false,
            samples_wanted: median.max(1) as usize,
            min_total_ns: min_ms * 1e6,
            started: Instant::now(),
            ns_per_iter: vec![],
        }
    }

    /// Whether to run the body once more (`bench_loop!` calls it each time round).
    pub fn step(&mut self) -> bool {
        if self.done {
            return false;
        }
        if self.left > 0 {
            self.left -= 1;
            return true;
        }
        self.finish_sample();
        if self.done {
            return false;
        }
        self.left = self.per_sample - 1;
        self.started = Instant::now();
        true
    }

    fn finish_sample(&mut self) {
        let elapsed = self.started.elapsed().as_nanos() as f64;
        if self.calibrating {
            if elapsed < self.min_total_ns && self.per_sample < 1_000_000_000 {
                let grow = if elapsed <= 0.0 { 10.0 } else { (self.min_total_ns * 1.2) / elapsed };
                self.per_sample = (self.per_sample as f64 * grow.clamp(2.0, 10.0)) as u64;
                return;
            }
            self.calibrating = false;
        }
        self.ns_per_iter.push(elapsed / self.per_sample as f64);
        if self.ns_per_iter.len() < self.samples_wanted {
            return;
        }
        self.done = true;
        let mut sorted = self.ns_per_iter.clone();
        sorted.sort_by(f64::total_cmp);
        let median = sorted[sorted.len() / 2];
        let text = format!(
            "{} ns per iteration (total: {} ns, iterations: {}, samples: {})",
            show_ns(median),
            with_commas((median * self.per_sample as f64) as i64),
            with_commas(self.per_sample as i64),
            self.ns_per_iter.len()
        );
        let at = self.at;
        let per_sample = self.per_sample;
        with(|s| {
            if let Some(r) = s.cur.as_mut() {
                r.bench = true;
                r.bench_ns = median;
                r.bench_iters = per_sample;
            }
            s.record(Kind::Info, &text, at);
            if s.opt.verbosity >= 0 {
                let line = format!("RESULT : {}:\n     {text}\n", s.display_name());
                s.txt(&line);
            }
        });
    }
}

fn with_commas(n: i64) -> String {
    let d = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

fn show_ns(ns: f64) -> String {
    if ns >= 100.0 {
        format!("{ns:.0}")
    } else if ns >= 10.0 {
        format!("{ns:.1}")
    } else {
        // %.3g
        let s = format!("{ns:.2e}");
        let v: f64 = s.parse().unwrap_or(ns);
        let t = show_f64(v);
        if t.len() > 5 { format!("{ns:.3}") } else { t }
    }
}

// ---- selecting ---------------------------------------------------------------

fn glob(p: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (p.chars().collect(), s.chars().collect());
    let (mut pi, mut si) = (0, 0);
    let (mut star, mut resume) = (None, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            resume = si;
        } else if let Some(st) = star {
            pi = st + 1;
            resume += 1;
            si = resume;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn matches(pattern: &str, t: &TestDesc, tag: &str) -> bool {
    let (p, tag_p) = match pattern.split_once(':') {
        Some((a, b)) => (a, b),
        None => (pattern, ""),
    };
    if !tag_p.is_empty() && !glob(tag_p, tag) {
        return false;
    }
    if let Some((sp, np)) = p.split_once('/') {
        return glob(sp, t.suite) && glob(np, t.name);
    }
    glob(p, t.name) || (tag_p.is_empty() && glob(p, t.suite))
}

fn selected(o: &Options, t: &TestDesc, tag: &str) -> bool {
    let inc = o.include.is_empty() || o.include.iter().any(|p| matches(p, t, tag));
    inc && !o.exclude.iter().any(|p| matches(p, t, tag))
}

// ---- the command line ----------------------------------------------------------

const USAGE: &str = "\
Usage: {program} [options] [filters]

Filters (globs, * and ?):
  Suite/name       a test; Suite/* a suite; name alone matches any suite's
  Suite/name:tag   one data row
  -Suite/name      excludes (a '-' filter needs a '/', ':', '*' or '?')

Options:
  -functions       list the tests, don't run them
  -datatags        list the tests with their data rows
  -o file,format   write results to a file (\"-\" is stdout); format is
                   txt, junit (junitxml), tap or json; the txt goes to
                   stdout as well unless -o sends stdout another format
  -silent          only failures and the totals
  -v1              also say when each test starts
  -v2              also every check that passes
  -repeat n        run everything n times
  -shuffle         run the suites and their tests in a random order
  -seed n          ...this one (the seed used is printed)
  -maxwarnings n   print at most n log lines (0: no limit; 2000)
  -iterations n    benchmarks: n iterations a sample, no calibration
  -median n        benchmarks: samples taken, median reported (5)
  -minimumtotal ms benchmarks: the shortest sample calibration accepts (20)
  -update-goldens  write picture checks' grabs as their goldens instead
                   of comparing
  -layout-check    after every incremental layout pass, lay out the whole
                   tree again and fail the test on any item the two place
                   differently (also RDIL_LAYOUT_CHECK=1 in the environment)
  -help            this

Exits with the number of failed tests, at most 127.
";

/// -1: bad command line; 1: done (help); 0: run.
fn parse(args: &[String], o: &mut Options) -> i32 {
    let mut i = 1;
    let num = |i: &mut usize, name: &str| -> Option<u64> {
        *i += 1;
        match args.get(*i).and_then(|v| v.parse().ok()) {
            Some(n) => Some(n),
            None => {
                eprintln!("{name} needs a number");
                None
            }
        }
    };
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "-help" | "--help" | "-h" => {
                let program = with(|s| s.program.clone());
                print!("{}", USAGE.replace("{program}", &program));
                return 1;
            }
            "-functions" => o.list_functions = true,
            "-datatags" => o.list_datatags = true,
            "-silent" => o.verbosity = -1,
            "-v1" => o.verbosity = 1,
            "-v2" => o.verbosity = 2,
            "-shuffle" => o.shuffle = true,
            "-update-goldens" => o.update_goldens = true,
            "-layout-check" => o.layout_check = true,
            "-seed" => match num(&mut i, "-seed") {
                Some(n) => o.seed = Some(n),
                None => return -1,
            },
            "-repeat" => match num(&mut i, "-repeat") {
                Some(n) if n >= 1 => o.repeat = n as u32,
                _ => return -1,
            },
            "-maxwarnings" => match num(&mut i, "-maxwarnings") {
                Some(n) => o.max_warnings = n as u32,
                None => return -1,
            },
            "-iterations" => match num(&mut i, "-iterations") {
                Some(n) => o.iterations = n,
                None => return -1,
            },
            "-median" => match num(&mut i, "-median") {
                Some(n) => o.median = n as u32,
                None => return -1,
            },
            "-minimumtotal" => match num(&mut i, "-minimumtotal") {
                Some(n) => o.minimum_total_ms = n as f64,
                None => return -1,
            },
            "-o" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("-o needs file,format");
                    return -1;
                };
                let format_of = |s: &str| match s {
                    "txt" => Some(Format::Txt),
                    "junit" | "junitxml" | "xml" => Some(Format::JUnit),
                    "tap" => Some(Format::Tap),
                    "json" => Some(Format::Json),
                    _ => None,
                };
                // file,format -- or format,file, which works too
                let out = match v.rsplit_once(',') {
                    None => (Format::Txt, v.clone()),
                    Some((l, r)) => match (format_of(r), format_of(l)) {
                        (Some(f), _) => (f, l.to_string()),
                        (None, Some(f)) => (f, r.to_string()),
                        _ => {
                            eprintln!("-o {v}: the format is txt, junit, tap or json");
                            return -1;
                        }
                    },
                };
                o.outputs.push(out);
            }
            _ if a.len() > 1 && a.starts_with('-') => {
                if !a.contains(['/', ':', '*', '?']) {
                    eprintln!("unknown option {a} (-help lists them; an exclusion needs a '/', ':', '*' or '?')");
                    return -1;
                }
                o.exclude.push(a[1..].to_string());
            }
            _ => o.include.push(a.to_string()),
        }
        i += 1;
    }
    0
}

// ---- running ---------------------------------------------------------------------

struct Hooks {
    init_suite: Option<fn()>,
    cleanup_suite: Option<fn()>,
    init: Option<fn()>,
    cleanup: Option<fn()>,
    fail_on_warning: bool,
}

/// A test with its row tags, as the runner schedules it.
struct Planned {
    desc: &'static TestDesc,
    tags: Vec<String>,
}

fn run_guarded(f: impl FnOnce(), at: Loc) {
    #[cfg(panic = "unwind")]
    {
        if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
            let msg = e
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| e.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic with no message".into());
            with(|s| s.report_failure(&format!("Caught unhandled panic: {msg}"), at, false));
        }
    }
    #[cfg(not(panic = "unwind"))]
    {
        let _ = at;
        f();
    }
}

fn begin(suite: &str, func: &str, tag: &str, file: &str, line: u32) {
    with(|s| {
        s.cur = Some(Result {
            suite: suite.into(),
            name: func.into(),
            tag: tag.into(),
            file: file.into(),
            line,
            ..Default::default()
        });
        s.suite = suite.into();
        s.func = func.into();
        s.row = tag.into();
        s.failed = false;
        s.skipped = false;
        s.xfail = None;
        s.expect_logs.clear();
        if s.opt.verbosity >= 1 {
            let line = format!("INFO   : {} entering\n", s.display_name());
            s.txt(&line);
        }
    });
}

fn end(t0: Instant, count_pass: bool) -> Outcome {
    with(|s| {
        let unmet: Vec<ExpectLog> = s.expect_logs.drain(..).filter(|e| !e.met).collect();
        for e in unmet {
            let msg = format!(
                "Expected {}{}{}, and none was logged",
                level_word(e.level),
                if e.re.is_some() { " matching " } else { " " },
                quote(&e.pattern)
            );
            s.report_failure(&msg, e.at, false);
        }
        s.xfail = None;
        let outcome = if s.failed {
            Outcome::Fail
        } else if s.skipped {
            Outcome::Skip
        } else {
            Outcome::Pass
        };
        let mut r = s.cur.take().unwrap_or_default();
        r.ms = t0.elapsed().as_secs_f64() * 1000.0;
        r.outcome = Some(outcome);
        match outcome {
            Outcome::Fail => s.failed_count += 1,
            Outcome::Skip => s.skipped_count += 1,
            Outcome::Pass if count_pass => {
                s.passed += 1;
                s.row = r.tag.clone();
                if s.opt.verbosity >= 0 {
                    let line = format!("PASS   : {}\n", s.display_name());
                    s.txt(&line);
                }
            }
            Outcome::Pass => {}
        }
        if outcome != Outcome::Pass || count_pass {
            s.results.push(r);
        }
        outcome
    })
}

fn run_suite_hook(suite: &str, func: &str, hook: fn(), first: &TestDesc) -> Outcome {
    let t0 = Instant::now();
    begin(suite, func, "", first.file, first.line);
    run_guarded(hook, Loc { file: first.file, line: first.line });
    end(t0, false)
}

fn run_one(p: &Planned, row: usize, hooks: &Hooks) {
    let t = p.desc;
    let t0 = Instant::now();
    begin(t.suite, t.name, &p.tags[row], t.file, t.line);
    let at = Loc { file: t.file, line: t.line };
    if let Some(h) = hooks.init {
        run_guarded(h, at);
    }
    let go = with(|s| !s.failed && !s.skipped);
    if go {
        match &t.kind {
            TestKind::Plain(f) | TestKind::Bench(f) => run_guarded(*f, at),
            TestKind::Rows { run, .. } => {
                let r = *run;
                run_guarded(move || r(row), at)
            }
            TestKind::Fixture { run, .. } => run_guarded(*run, at),
            TestKind::Hooks { .. } | TestKind::FailOnWarning => {}
        }
    }
    if let Some(h) = hooks.cleanup {
        run_guarded(h, at);
    }
    end(t0, true);
}

/// A small fixed PRNG for -shuffle (no crate, no OS randomness needed).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = (self.next() % (i as u64 + 1)) as usize;
            v.swap(i, j);
        }
    }
}

/// Runs the tests the command line selects; returns the number that failed (at most
/// 127). `-help` lists the options.
pub fn run(args: &[String]) -> i32 {
    let program = args
        .first()
        .map(|a| {
            let b = base_name(a);
            let b = match b.rfind('.') {
                Some(d) if d > 0 => &b[..d],
                _ => b,
            };
            // cargo names a test binary `<name>-<16 hex digits>`: the name is the program
            match b.rsplit_once('-') {
                Some((name, hash)) if hash.len() == 16 && hash.bytes().all(|c| c.is_ascii_hexdigit()) => name.to_string(),
                _ => b.to_string(),
            }
        })
        .unwrap_or_else(|| "tests".into());
    with(|s| s.program = program);
    let mut o = Options::default();
    match parse(args, &mut o) {
        -1 => return 127,
        1 => return 0,
        _ => {}
    }

    // The registrations: suites in the order of their first test in the source (file,
    // line); tests in source order. Hooks and fail-on-warning gathered per suite.
    let mut all = registry::all();
    all.sort_by(|a, b| (a.file, a.line).cmp(&(b.file, b.line)));
    let mut suite_order: Vec<&'static str> = vec![];
    let mut by_suite: BTreeMap<&'static str, Vec<Planned>> = BTreeMap::new();
    let mut hooks: BTreeMap<&'static str, Hooks> = BTreeMap::new();
    for d in all {
        let h = hooks.entry(d.suite).or_insert(Hooks {
            init_suite: None,
            cleanup_suite: None,
            init: None,
            cleanup: None,
            fail_on_warning: false,
        });
        match &d.kind {
            TestKind::Hooks { init_suite, cleanup_suite, init, cleanup } => {
                h.init_suite = h.init_suite.or(*init_suite);
                h.cleanup_suite = h.cleanup_suite.or(*cleanup_suite);
                h.init = h.init.or(*init);
                h.cleanup = h.cleanup.or(*cleanup);
                continue;
            }
            TestKind::FailOnWarning => {
                h.fail_on_warning = true;
                continue;
            }
            TestKind::Fixture { init_suite, cleanup_suite, .. } => {
                h.init_suite = h.init_suite.or(Some(*init_suite));
                h.cleanup_suite = h.cleanup_suite.or(Some(*cleanup_suite));
            }
            _ => {}
        }
        let tags = match &d.kind {
            TestKind::Rows { tags, .. } => tags(),
            _ => vec![String::new()],
        };
        if !by_suite.contains_key(d.suite) {
            suite_order.push(d.suite);
        }
        by_suite.entry(d.suite).or_default().push(Planned { desc: d, tags });
    }

    if o.list_functions || o.list_datatags {
        for suite in &suite_order {
            for p in &by_suite[suite] {
                let has_rows = !(p.tags.len() == 1 && p.tags[0].is_empty());
                if o.list_datatags && has_rows {
                    for tag in &p.tags {
                        if selected(&o, p.desc, tag) {
                            println!("{suite}/{}:{tag}", p.desc.name);
                        }
                    }
                } else if p.tags.iter().any(|t| selected(&o, p.desc, t)) {
                    let b = if matches!(p.desc.kind, TestKind::Bench(_)) { "  (benchmark)" } else { "" };
                    println!("{suite}/{}{b}", p.desc.name);
                }
            }
        }
        return 0;
    }

    // where the output goes
    let mut files: Vec<(Format, Option<File>)> = vec![];
    let mut stdout_txt = true;
    let mut txt: Vec<Sink> = vec![];
    for (fmt, path) in &o.outputs {
        if path == "-" {
            if *fmt != Format::Txt {
                stdout_txt = false;
            }
            files.push((*fmt, None));
            continue;
        }
        match File::create(path) {
            Ok(f) => {
                if *fmt == Format::Txt {
                    txt.push(Sink::File(f));
                } else {
                    files.push((*fmt, Some(f)));
                }
            }
            Err(_) => {
                eprintln!("cannot write {path}");
                return 127;
            }
        }
    }
    if stdout_txt {
        txt.insert(0, Sink::Stdout);
    }

    let shuffle = o.shuffle;
    let seed = o.seed.unwrap_or_else(|| {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(1);
        (t as u64) ^ (std::process::id() as u64).rotate_left(32)
    });
    let repeat = o.repeat;
    with(|s| {
        s.opt = o.clone();
        s.txt = txt;
        s.stdout_txt = stdout_txt;
    });
    install_panic_hook();
    let previous_hook = log::set_hook(Some(on_log));

    let program = with(|s| s.program.clone());
    with(|s| {
        s.txt(&format!("********* Start testing of {program} *********\n"));
        s.txt(&format!("Config: Using rdil Test {VERSION}\n"));
        if shuffle {
            s.txt(&format!("Config: shuffled, -seed {seed}\n"));
        }
    });
    let started = Instant::now();
    let mut rng = Rng(seed);

    for _ in 0..repeat {
        let mut suites = suite_order.clone();
        if shuffle {
            rng.shuffle(&mut suites);
        }
        for suite in suites {
            let mut tests: Vec<&Planned> = by_suite[suite].iter().collect();
            if shuffle {
                rng.shuffle(&mut tests);
            }
            let todo: Vec<(&Planned, usize)> = tests
                .iter()
                .flat_map(|p| (0..p.tags.len()).map(move |r| (*p, r)))
                .filter(|(p, r)| selected(&o, p.desc, &p.tags[*r]))
                .collect();
            if todo.is_empty() {
                continue;
            }
            let h = &hooks[suite];
            with(|s| s.fail_on_warning = h.fail_on_warning);
            if let Some(init_suite) = h.init_suite {
                match run_suite_hook(suite, "initTestCase", init_suite, todo[0].0.desc) {
                    Outcome::Fail => continue,
                    Outcome::Skip => {
                        with(|s| {
                            let hook = s.results.pop().unwrap_or_default();
                            s.skipped_count -= 1;
                            for (p, r) in &todo {
                                let mut x = hook.clone();
                                x.name = p.desc.name.into();
                                x.tag = p.tags[*r].clone();
                                x.ms = 0.0;
                                s.results.push(x);
                                s.skipped_count += 1;
                            }
                        });
                        continue;
                    }
                    Outcome::Pass => {}
                }
            }
            for (p, r) in &todo {
                run_one(p, *r, h);
            }
            if let Some(c) = h.cleanup_suite {
                run_suite_hook(suite, "cleanupTestCase", c, todo[0].0.desc);
            }
            with(|s| s.fail_on_warning = false);
        }
    }

    let total_ms = started.elapsed().as_secs_f64() * 1000.0;
    let failed = with(|s| {
        let line = format!(
            "Totals: {} passed, {} failed, {} skipped, {:.0}ms\n",
            s.passed, s.failed_count, s.skipped_count, total_ms
        );
        s.txt(&line);
        s.txt(&format!("********* Finished testing of {program} *********\n"));
        s.failed_count
    });
    log::set_hook(previous_hook);
    for (fmt, file) in files {
        let text = with(|s| match fmt {
            Format::Txt => String::new(),
            Format::JUnit => write_junit(s, total_ms),
            Format::Tap => write_tap(s),
            Format::Json => write_json(s, total_ms),
        });
        match file {
            Some(mut f) => {
                let _ = f.write_all(text.as_bytes());
            }
            None => {
                let _ = std::io::stdout().write_all(text.as_bytes());
            }
        }
    }
    failed.min(127) as i32
}

/// A panic in a test with unwinding is caught by `run_guarded`; with `panic = abort`
/// (a device test build) the hook reports the test it died in and the totals, as DIL
/// Test's crash handler does, before the process goes.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if cfg!(panic = "unwind") {
            previous(info);
            return;
        }
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".into());
        if let Ok(mut g) = STATE.try_lock()
            && let Some(s) = g.as_mut()
        {
            let name = if s.cur.is_some() { s.display_name() } else { "(between tests)".into() };
            let text = format!(
                "FAIL!  : {name} Received a fatal error: {msg}\nTotals: {} passed, {} failed, {} skipped (crashed)\n",
                s.passed,
                s.failed_count + 1,
                s.skipped_count
            );
            let _ = std::io::stdout().write_all(text.as_bytes());
            let _ = std::io::stdout().flush();
        }
    }));
}

// ---- machine-readable outputs ------------------------------------------------------

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' && c != '\r' => out.push('?'),
            c => out.push(c),
        }
    }
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn seconds(ms: f64) -> String {
    format!("{:.3}", ms / 1000.0)
}

fn full_name(r: &Result) -> String {
    format!("{}::{}({})", r.suite, r.name, r.tag)
}

fn where_(m: &Message) -> String {
    if m.file.is_empty() { String::new() } else { format!("{}:{}", base_name(&m.file), m.line) }
}

fn outcome(r: &Result) -> Outcome {
    r.outcome.unwrap_or(Outcome::Pass)
}

fn write_junit(s: &State, total_ms: f64) -> String {
    let mut suites: Vec<&str> = vec![];
    for r in &s.results {
        if !suites.contains(&r.suite.as_str()) {
            suites.push(&r.suite);
        }
    }
    let mut f = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    f += &format!(
        "<testsuites name=\"{}\" tests=\"{}\" failures=\"{}\" skipped=\"{}\" time=\"{}\">\n",
        xml_escape(&s.program),
        s.passed + s.failed_count + s.skipped_count,
        s.failed_count,
        s.skipped_count,
        seconds(total_ms)
    );
    for suite in suites {
        let rs: Vec<&Result> = s.results.iter().filter(|r| r.suite == suite).collect();
        let fails = rs.iter().filter(|r| outcome(r) == Outcome::Fail).count();
        let skips = rs.iter().filter(|r| outcome(r) == Outcome::Skip).count();
        let ms: f64 = rs.iter().map(|r| r.ms).sum();
        f += &format!(
            "  <testsuite name=\"{}\" tests=\"{}\" failures=\"{fails}\" skipped=\"{skips}\" time=\"{}\">\n",
            xml_escape(suite),
            rs.len(),
            seconds(ms)
        );
        for r in rs {
            let name = if r.tag.is_empty() { r.name.clone() } else { format!("{}({})", r.name, r.tag) };
            f += &format!(
                "    <testcase name=\"{}\" classname=\"{}\" time=\"{}\"",
                xml_escape(&name),
                xml_escape(suite),
                seconds(r.ms)
            );
            let (mut body, mut out) = (String::new(), String::new());
            for m in &r.messages {
                let first = m.text.split('\n').next().unwrap_or("");
                match m.kind {
                    Kind::Fail | Kind::XPass => {
                        body += &format!(
                            "      <failure type=\"{}\" message=\"{}\">{}</failure>\n",
                            if m.kind == Kind::XPass { "xpass" } else { "fail" },
                            xml_escape(first),
                            xml_escape(&format!("{}\nat {}", m.text, where_(m)))
                        )
                    }
                    Kind::Skip => body += &format!("      <skipped message=\"{}\"/>\n", xml_escape(&m.text)),
                    _ => {
                        if m.kind == Kind::XFail {
                            out += "XFAIL: ";
                        }
                        out += &m.text;
                        out.push('\n');
                    }
                }
            }
            if r.bench {
                body += &format!(
                    "      <properties><property name=\"ns_per_iteration\" value=\"{}\"/><property name=\"iterations\" value=\"{}\"/></properties>\n",
                    show_f64(r.bench_ns),
                    r.bench_iters
                );
            }
            if !out.is_empty() {
                body += &format!("      <system-out>{}</system-out>\n", xml_escape(&out));
            }
            if body.is_empty() {
                f += "/>\n";
            } else {
                f += &format!(">\n{body}    </testcase>\n");
            }
        }
        f += "  </testsuite>\n";
    }
    f += "</testsuites>\n";
    f
}

fn write_tap(s: &State) -> String {
    let mut f = format!("TAP version 13\n1..{}\n", s.results.len());
    for (i, r) in s.results.iter().enumerate() {
        let mut directive = String::new();
        for m in &r.messages {
            if m.kind == Kind::Skip && outcome(r) == Outcome::Skip {
                directive = format!(" # SKIP {}", m.text);
            }
        }
        f += &format!(
            "{} {} - {}{directive}\n",
            if outcome(r) == Outcome::Fail { "not ok" } else { "ok" },
            i + 1,
            full_name(r)
        );
        if outcome(r) == Outcome::Fail {
            f += "  ---\n";
            for m in &r.messages {
                if m.kind == Kind::Fail || m.kind == Kind::XPass {
                    f += &format!("  message: |\n    {}\n  at: {}\n", m.text.replace('\n', "\n    "), where_(m));
                }
            }
            f += "  ...\n";
        }
        if r.bench {
            f += &format!("# {}: {} ns per iteration\n", full_name(r), show_f64(r.bench_ns));
        }
    }
    f
}

fn write_json(s: &State, total_ms: f64) -> String {
    let mut f = format!(
        "{{\n  \"program\": \"{}\",\n  \"passed\": {},\n  \"failed\": {},\n  \"skipped\": {},\n  \"ms\": {},\n  \"tests\": [",
        json_escape(&s.program),
        s.passed,
        s.failed_count,
        s.skipped_count,
        show_f64(total_ms)
    );
    for (i, r) in s.results.iter().enumerate() {
        let o = match outcome(r) {
            Outcome::Fail => "fail",
            Outcome::Skip => "skip",
            Outcome::Pass => "pass",
        };
        f += &format!(
            "{}\n    {{ \"suite\": \"{}\", \"name\": \"{}\", \"tag\": \"{}\", \"result\": \"{o}\", \"ms\": {}",
            if i == 0 { "" } else { "," },
            json_escape(&r.suite),
            json_escape(&r.name),
            json_escape(&r.tag),
            show_f64(r.ms)
        );
        if r.bench {
            f += &format!(", \"ns_per_iteration\": {}, \"iterations\": {}", show_f64(r.bench_ns), r.bench_iters);
        }
        f += ", \"messages\": [";
        for (j, m) in r.messages.iter().enumerate() {
            f += &format!(
                "{}{{ \"type\": \"{}\", \"text\": \"{}\", \"file\": \"{}\", \"line\": {} }}",
                if j == 0 { "" } else { ", " },
                m.kind.json(),
                json_escape(&m.text),
                json_escape(base_name(&m.file)),
                m.line
            );
        }
        f += "] }";
    }
    f += "\n  ]\n}\n";
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globbing() {
        assert!(glob("a*c", "abc"));
        assert!(glob("a?c", "abc"));
        assert!(glob("*", ""));
        assert!(!glob("a?c", "ac"));
        assert!(glob("*b*", "abc"));
        assert!(!glob("b*", "abc"));
    }

    #[test]
    fn commas_and_ns() {
        assert_eq!(with_commas(1234567), "1,234,567");
        assert_eq!(with_commas(-1000), "-1,000");
        assert_eq!(with_commas(12), "12");
        assert_eq!(show_ns(123.4), "123");
        assert_eq!(show_ns(12.34), "12.3");
    }

    #[test]
    fn two_lines_align() {
        assert_eq!(two_lines("Actual  ", "a", "1", "Expected", "bb", "2"), "\n   Actual   (a) : 1\n   Expected (bb): 2");
    }
}
