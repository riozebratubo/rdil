//! The host's logs and debug switches (DIL's dil_app_android.cpp, "Frame timings and debug
//! switches"), under DIL's own tags and properties, so the same device scripts read both:
//!
//! - `debug.dil.frames 1`          frame timings, a line a second under "dilframe" (a
//!   second with frames: an idle screen logs nothing, since it draws nothing)
//! - `debug.dil.force 1|2|3`       every frame built; 2 and drawn whole; 3 and every
//!   layout and recording thrown away first
//! - `debug.dil.theme dark|light`  `Theme.dark` from outside
//! - `debug.dil.mem <anything>`    the memory rdil holds, under "dilmem"
//! - `debug.dil.cache 0|1`         static subtrees drawn from their recordings, or not
//! - `debug.dil.dyncache 0|1`      any subtree that drew the same twice, or static ones
//! - `debug.dil.layout 0|1`        only what changed laid out, or the whole tree
//! - `debug.dil.partial 0|1`       only what changed drawn, or whole frames (P14)
//! - `debug.dil.fast 0|1`          fast frames, or every frame built
//! - `debug.dil.flick 0|1`         every Flickable's motion, under "dilflick"
//! - `debug.dil.bigcores 0|1`      see [`PerfHint`]
//!
//! Set with `adb shell setprop`. Read on every frame drawn (a property is a shared-memory
//! read) and acted on when one changes: an idle app draws nothing, so a check sets the
//! property and then wakes the app with any input.

use rdil_core::log::Level;
use rdil_core::trace;
use rdil_render::draw::{DrawCmd, DrawIdx, DrawList, DrawVert};
use rdil_sys::android::ndk::{self, HintSessionOf, Priority, log_write};
use rdil_sys::time::system_property;
use rdil_ui::Cx;
use rdil_ui::phase;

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

// ---- frame timings --------------------------------------------------------------------------------

/// Why a frame was built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    Woke,
    Due,
    Asked,
}

#[derive(Debug, Default)]
pub(crate) struct FrameLog {
    pub on: bool,
    /// debug.dil.force
    pub force: i32,
    /// when this second began, and when the properties were last read (ms)
    window: f64,
    checked: f64,
    frames: i32,
    /// over 12 ms before the swap
    slow: i32,
    pub partial: i32,
    /// unchanged: neither drawn nor swapped
    pub skipped: i32,
    pub fast: i32,
    /// screens built, drawn or not: what costs the CPU
    built: i32,
    built_sum: f64,
    why: [i32; 3],
    /// a fast frame was tried, and refused
    pub refused: i32,
    /// the share of the screen drawn, summed
    pub area: f64,
    build_sum: f64,
    build_max: f64,
    gpu_max: f64,
    swap_max: f64,
    all_max: f64,
    pub damage_sum: f64,
    verts: usize,
    cmds: usize,
}

impl FrameLog {
    pub(crate) fn built(&mut self, ms: f64, why: Why, dl: &DrawList) {
        self.built += 1;
        self.built_sum += ms;
        self.why[why as usize] += 1;
        self.verts += dl.vertices().len();
        self.cmds += dl.commands().len();
    }

    pub(crate) fn add(&mut self, build: f64, gpu: f64, swap: f64) {
        self.frames += 1;
        self.build_sum += build;
        self.build_max = self.build_max.max(build);
        self.gpu_max = self.gpu_max.max(gpu);
        self.swap_max = self.swap_max.max(swap);
        self.all_max = self.all_max.max(build + gpu);
        if build + gpu > 12.0 {
            self.slow += 1;
        }
    }

    pub(crate) fn tick(&mut self, now: f64) {
        if now - self.checked > 1000.0 {
            self.checked = now;
            self.on = prop("debug.dil.frames").starts_with('1');
            self.force = prop("debug.dil.force").parse().unwrap_or(0);
            phase::set_on(self.on);
        }
        if now - self.window < 1000.0 {
            return;
        }
        let st = phase::take();
        if self.on && (self.frames > 0 || self.fast > 0 || self.built > 0) {
            let n = self.frames.max(1) as f64;
            let [woke, due, asked] = self.why;
            info(
                "dilframe",
                &format!(
                    "frames {} slow {} build avg {} max {} gpu max {} swap max {} cpu max {} | partial {} skipped {} drawn {}% of the screen | fast {} | built {} ({} ms) woke {woke} due {due} asked {asked} refused {}",
                    self.frames, self.slow, rdil_core::text::fixed((self.build_sum / n) as f64, 2), rdil_core::text::fixed((self.build_max) as f64, 2), rdil_core::text::fixed((self.gpu_max) as f64, 2), rdil_core::text::fixed((self.swap_max) as f64, 2), rdil_core::text::fixed((self.all_max) as f64, 2), self.partial, self.skipped, rdil_core::text::fixed((if self.frames > 0 { 100.0 * self.area / n } else { 0.0 }) as f64, 0), self.fast, self.built, rdil_core::text::fixed((self.built_sum) as f64, 1), self.refused
                ),
            );
            if self.built > 0 && st.builds > 0 {
                let b = st.builds as f64;
                let steps: String = phase::NAMES.iter().zip(st.ms).map(|(n, ms)| format!(" {n} {}", rdil_core::text::fixed((ms / b) as f64, 3))).collect();
                info("dilframe", &format!("steps per build (ms):{steps}"));
                let one = |p: phase::Phase| st.ms[p as usize] / b;
                info(
                    "dilframe",
                    &format!(
                        "phases per build: input {} layout {} paint {} end {} | damage {} ms | verts {} cmds {} per end",
                        rdil_core::text::fixed((one(phase::Phase::Input)) as f64, 3),
                        rdil_core::text::fixed((st.layout_ms / b) as f64, 3),
                        rdil_core::text::fixed((one(phase::Phase::Render)) as f64, 3),
                        rdil_core::text::fixed((one(phase::Phase::End)) as f64, 3),
                        rdil_core::text::fixed((self.damage_sum / b) as f64, 3),
                        self.verts / self.built as usize,
                        self.cmds / self.built as usize
                    ),
                );
            }
        }
        *self = FrameLog { on: self.on, force: self.force, window: now, checked: self.checked, ..FrameLog::default() };
    }
}

// ---- the switches -------------------------------------------------------------------------------------

/// What rdil itself holds on the CPU side, besides what `dumpsys meminfo` sees.
fn log_memory(cx: &Cx, dl: &DrawList) {
    let a = rdil_render::font::atlas_stats();
    let (v, i, c) = (dl.vertices().len(), dl.indices().len(), dl.commands().len());
    let draw = v * size_of::<DrawVert>() + i * size_of::<DrawIdx>() + c * size_of::<DrawCmd>();
    info(
        "dilmem",
        &format!(
            "items {} | draw list {draw} B ({v} vtx, {i} idx, {c} cmds) | atlas {} pages {}x{} = {} B, {} glyphs, {} faces | recordings {} B | malloc in use {} B",
            cx.tree.item_count(),
            a.pages,
            a.page_w,
            a.page_h,
            a.pages as usize * a.page_w as usize * a.page_h as usize,
            a.glyphs,
            a.faces,
            cx.tree.paint_cache_counters().bytes,
            ndk::malloc_in_use()
        ),
    );
}

fn flick_line(line: &str) {
    info("dilflick", line);
}

#[derive(Debug)]
pub(crate) struct DebugProps {
    last: [String; 8],
    /// partial redraw allowed
    pub partial: bool,
}

impl Default for DebugProps {
    fn default() -> DebugProps {
        DebugProps { last: Default::default(), partial: true }
    }
}

impl DebugProps {
    pub(crate) fn tick(&mut self, cx: &mut Cx, dl: &DrawList) {
        const NAMES: [&str; 8] = ["debug.dil.theme", "debug.dil.mem", "debug.dil.cache", "debug.dil.layout", "debug.dil.dyncache", "debug.dil.partial", "debug.dil.fast", "debug.dil.flick"];
        for (i, name) in NAMES.iter().enumerate() {
            let v = prop(name);
            if v == self.last[i] {
                continue;
            }
            self.last[i].clone_from(&v);
            let on = !v.starts_with('0');
            match i {
                7 => cx.tree.set_flick_trace(if v.is_empty() || !on { None } else { Some(flick_line) }),
                _ if v.is_empty() => {}
                0 => {
                    if v == "dark" || v == "light" {
                        rdil_ui::screen::set_theme_dark(cx, v == "dark");
                    }
                }
                1 => log_memory(cx, dl),
                2 => cx.tree.set_paint_caching(on),
                3 => cx.tree.set_incremental_layout(on),
                4 => cx.tree.set_dynamic_paint_caching(on),
                5 => self.partial = on,
                _ => cx.tree.set_fast_frames(on),
            }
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
    prop_ms: f64,
    /// None by itself (no session), else never or always
    mode: Option<bool>,
    hold_ms: f64,
    heavy_div: f64,
}

impl Default for PerfHint {
    fn default() -> PerfHint {
        PerfHint { looked: false, session: None, target: 0, all: Vec::new(), big: Vec::new(), pinned: false, until_ms: 0.0, prop_ms: f64::NEG_INFINITY, mode: None, hold_ms: 1000.0, heavy_div: 3.0 }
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
        self.all = (0..caps.len()).collect();
        self.big = (0..caps.len()).filter(|&i| caps[i] > lo).collect();
        crate::logi(&format!("frame thread: {} of {} cores kept for heavy frames (no performance hint)", self.big.len(), caps.len()));
    }

    fn pin(&mut self, on: bool) {
        if on == self.pinned {
            return;
        }
        if ndk::set_affinity(if on { &self.big } else { &self.all }) {
            self.pinned = on;
            trace::counter("dil big cores", on as i64);
        } else if on {
            self.big.clear(); // refused: not asked again
        }
    }

    /// One frame's work, start to swap, at `now_ms`.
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
        } else if self.pinned && now_ms > self.until_ms {
            self.pin(false);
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
