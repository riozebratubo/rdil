//! The host's logs and debug switches (DIL's dil_app_android.cpp, "Frame timings and debug
//! switches"), under DIL's own tags and properties, so the same device scripts read both.
//!
//! The frame log and the switches are every host's (rdil-ui's `hostloop`); here a switch is
//! a system property, `debug.dil.<name>` for the switch `<name>`:
//!
//! - `debug.dil.frames 1`          frame timings, a few lines a second under "dilframe" (a
//!   second with frames: an idle screen logs nothing, since it draws nothing)
//! - `debug.dil.force 1|2|3`       every frame built; 2 and drawn whole; 3 and every
//!   layout and recording thrown away first
//! - `debug.dil.pace 1`            a line a frame: how it was paced
//! - `debug.dil.partial 0|1`       only what changed drawn, or whole frames (P14)
//! - `debug.dil.fast 0|1`          fast frames, or every frame built
//! - `debug.dil.divisor 0|1`       frames that cannot keep up shown every second (third,
//!   fourth) vsync, evenly, or one started at every vsync whatever they cost
//! - `debug.dil.cache 0|1`         static subtrees drawn from their recordings, or not
//! - `debug.dil.dyncache 0|1`      any subtree that drew the same twice, or static ones
//! - `debug.dil.layout 0|1`        only what changed laid out, or the whole tree
//! - `debug.dil.flick 0|1`         every Flickable's motion, under "dilflick"
//! - `debug.dil.theme dark|light`  `Theme.dark` from outside
//! - `debug.dil.mem <anything>`    the memory rdil holds, under "dilmem"
//!
//! and this host's own:
//!
//! - `debug.dil.vsyncpace 0|1`     each frame started when a vsync is heard, or the moment
//!   it is asked for
//! - `debug.dil.bigcores 0|1`      see [`PerfHint`]
//! - `debug.dil.cost <ms>`         for tests: every frame takes this much longer (a busy
//!   loop), to see how a slow app is paced without having one
//!
//! Set with `adb shell setprop`. Read a few times a second in which frames are made (a
//! property is a shared-memory read) and acted on when one changes: an idle app draws
//! nothing, so a check sets the property and then wakes the app with any input.

use rdil_core::log::Level;
use rdil_core::trace;
use rdil_render::draw::DrawList;
use rdil_sys::android::ndk::{self, HintSessionOf, Priority, log_write};
use rdil_sys::time::system_property;
use rdil_ui::Cx;
use rdil_ui::hostloop::{FrameLog, Switches};

fn sink(level: Level, tag: &str, text: &str) {
    let p = match level {
        Level::Debug => Priority::Debug,
        Level::Info => Priority::Info,
        Level::Warning => Priority::Warn,
        Level::Error => Priority::Error,
    };
    log_write(p, tag, text);
}

/// The log to logcat, and the trace markers to ATrace.
pub(crate) fn install() {
    rdil_core::log::set_sink(Some(sink));
    trace::set_api(trace::Api { enabled: ndk::atrace::enabled, begin: ndk::atrace::begin, end: ndk::atrace::end, counter: ndk::atrace::counter });
}

fn info(tag: &str, text: &str) {
    log_write(Priority::Info, tag, text);
}

fn prop(name: &str) -> String {
    system_property(name).unwrap_or_default()
}

// ---- the switches -------------------------------------------------------------------------------------

fn flick_line(line: &str) {
    info("dilflick", line);
}

/// The debug switches as system properties: the shared ones ([`Switches`], `debug.dil.<name>`
/// for the switch `<name>`) and this host's own.
#[derive(Debug)]
pub(crate) struct Props {
    pub s: Switches,
    /// debug.dil.vsyncpace: frames start at a vsync
    pub pace_vsync: bool,
    /// debug.dil.cost: every frame takes this much longer (ms), for tests
    pub cost_ms: f64,
    /// when they were last read (ms)
    read_ms: f64,
}

impl Default for Props {
    fn default() -> Props {
        let mut s = Switches::default();
        s.flick = Some(flick_line);
        Props { s, pace_vsync: true, cost_ms: 0.0, read_ms: f64::NEG_INFINITY }
    }
}

impl Props {
    /// Read a few times a second in which frames are made, and acted on when one changes.
    pub(crate) fn tick(&mut self, cx: &mut Cx, dl: &DrawList, log: &mut FrameLog, now_ms: f64) {
        if now_ms - self.read_ms < 250.0 {
            return;
        }
        self.read_ms = now_ms;
        self.s.read(cx, |name| prop(&format!("debug.dil.{name}")));
        log.set(&self.s);
        self.pace_vsync = !prop("debug.dil.vsyncpace").starts_with('0');
        self.cost_ms = prop("debug.dil.cost").trim().parse().unwrap_or(0.0);
        if std::mem::take(&mut self.s.mem_changed) {
            rdil_ui::hostloop::log_memory(cx, dl, Some(ndk::malloc_in_use()));
        }
    }
}

/// Time to first frame, once, under "dilstart": from the process starting, which is what a
/// person tapping the icon waits through, and from the app's start, which is what this code
/// controls.
pub(crate) fn log_startup(shown_ms: f64, started_ms: f64) {
    let now_ms = ndk::now_seconds() * 1000.0;
    let since = ndk::process_age().map_or(-1.0, |a| a * 1000.0 - (now_ms - shown_ms));
    info("dilstart", &format!("first frame shown {} ms after the app started, {dil_0} ms after the process started", rdil_core::text::fixed((shown_ms - started_ms) as f64, 1), dil_0 = rdil_core::text::fixed(since, 0)));
}

// ---- the frame thread's cores -----------------------------------------------------------------------------

/// The frame thread's performance hint (ADPF, API 33): each built frame's work against the
/// display's period, so the scheduler sizes the thread to it. Without one, a frame thread
/// busy a fifth of the time is left on the small cores, and a frame painting new content
/// there takes two or three periods.
///
/// Where there is no session -- before API 33, or a phone whose power HAL has no hint
/// support -- the thread is kept on the bigger cores itself, for a second after each frame
/// whose work took a third of the period or more: a scroll or an animation with work to
/// do, not a blinking cursor. `debug.dil.bigcores` 0 turns that off, 1 does it even with a
/// session; `.hold` (ms) and `.div` try others.
#[derive(Debug)]
pub(crate) struct PerfHint {
    looked: bool,
    session: Option<HintSessionOf>,
    /// ns, as the session was last told
    target: i64,
    all: Vec<usize>,
    /// the cores above the smallest capacity, when they differ; empty when not, or refused
    big: Vec<usize>,
    pinned: bool,
    until_ms: f64,
    /// when the other threads were last looked over ([`PerfHint::free_others`])
    swept_ms: f64,
    prop_ms: f64,
    /// None by itself (no session), else never or always
    mode: Option<bool>,
    hold_ms: f64,
    heavy_div: f64,
}

impl Default for PerfHint {
    fn default() -> PerfHint {
        PerfHint { looked: false, session: None, target: 0, all: Vec::new(), big: Vec::new(), pinned: false, until_ms: 0.0, swept_ms: 0.0, prop_ms: f64::NEG_INFINITY, mode: None, hold_ms: 1000.0, heavy_div: 3.0 }
    }
}

impl PerfHint {
    fn find_big(&mut self) {
        let read = |p: String| std::fs::read_to_string(p).ok().and_then(|t| t.trim().parse::<i64>().ok());
        let caps: Vec<i64> = (0..).map_while(|n| read(format!("/sys/devices/system/cpu/cpu{n}/cpu_capacity")).or_else(|| read(format!("/sys/devices/system/cpu/cpu{n}/cpufreq/cpuinfo_max_freq")))).collect();
        let (Some(&lo), Some(&hi)) = (caps.iter().min(), caps.iter().max()) else { return };
        if lo <= 0 || hi <= lo {
            return; // all the same, or unreadable
        }
        // what the thread may run on as it is: what it goes back to, and the most the bigger
        // cores are chosen from
        let Some(all) = ndk::affinity() else { return };
        self.all = all.into_iter().filter(|&i| i < caps.len()).collect();
        self.big = self.all.iter().copied().filter(|&i| caps[i] > lo).collect();
        if self.big.len() == self.all.len() {
            self.big.clear();
        }
        if self.big.is_empty() {
            return;
        }
        crate::logi(&format!("frame thread: {} of {} cores kept for heavy frames (no performance hint)", self.big.len(), caps.len()));
    }

    fn pin(&mut self, on: bool) {
        if on == self.pinned {
            return;
        }
        if ndk::set_affinity(if on { &self.big } else { &self.all }) {
            self.pinned = on;
            trace::counter("dil big cores", on as i64);
            if !on {
                self.free_others();
            }
        } else if on {
            self.big.clear(); // refused: not asked again
        }
    }

    /// A thread started by the frame thread while it is kept on the bigger cores is born
    /// kept on them, and nothing ever lets it go: a worker, a decoder, a Java thread made
    /// under a JNI call. So each other thread of the process found with exactly that set is
    /// given the whole one back -- when the frame thread is let go itself, and once a second
    /// while it is kept.
    fn free_others(&mut self) {
        self.swept_ms = ndk::now_seconds() * 1000.0;
        if !self.big.is_empty() {
            ndk::free_threads(&self.big, &self.all);
        }
    }

    /// Kept on the bigger cores until when (ms): what the loop's sleep is cut short for, so
    /// a thread gone idle is let go too.
    pub(crate) fn kept_until(&self) -> Option<f64> {
        self.pinned.then_some(self.until_ms)
    }

    /// No frame was shown: the thread is let go once its time has passed.
    pub(crate) fn rest(&mut self, now_ms: f64) {
        if !self.pinned {
            return;
        }
        if now_ms > self.until_ms {
            self.pin(false);
        } else if now_ms - self.swept_ms > 1000.0 {
            self.free_others();
        }
    }

    /// One frame's work -- built, drawn and handed to the display, without any wait for the
    /// display itself -- at `now_ms`.
    pub(crate) fn frame(&mut self, work_ms: f64, period_s: f64, now_ms: f64) {
        if now_ms - self.prop_ms > 1000.0 {
            self.prop_ms = now_ms;
            self.mode = match prop("debug.dil.bigcores").bytes().next() {
                Some(b'0') => Some(false),
                Some(b'1') => Some(true),
                _ => None,
            };
            let num = |n, or| prop(n).parse::<u32>().ok().filter(|v| *v > 0).map_or(or, f64::from);
            self.hold_ms = num("debug.dil.bigcores.hold", 1000.0);
            self.heavy_div = num("debug.dil.bigcores.div", 3.0);
        }
        let period = if period_s > 0.0 { period_s } else { 1.0 / 60.0 };
        self.hint(work_ms, period);
        if !self.mode.unwrap_or(self.session.is_none()) {
            self.pin(false);
            return;
        }
        if self.big.is_empty() {
            return;
        }
        if work_ms >= period * 1000.0 / self.heavy_div {
            self.until_ms = now_ms + self.hold_ms;
            self.pin(true);
            if self.pinned && now_ms - self.swept_ms > 1000.0 {
                self.free_others();
            }
        } else {
            self.rest(now_ms);
        }
    }

    fn hint(&mut self, work_ms: f64, period: f64) {
        let want = (period * 1e9) as i64;
        if !self.looked {
            self.looked = true;
            self.session = HintSessionOf::new(want);
            self.target = want;
            self.find_big();
        }
        let Some(s) = &self.session else { return };
        // a display switching rate (120 Hz to 60, a saver) moves the target with it
        if (want - self.target).abs() > self.target / 16 {
            s.update_target(want);
            self.target = want;
        }
        let ns = (work_ms * 1e6) as i64;
        if ns > 0 {
            s.report(ns);
        }
    }
}
