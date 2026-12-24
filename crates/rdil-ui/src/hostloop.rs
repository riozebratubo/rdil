//! What every host's frame loop does the same way (DIL's dil_host_loop.h), above what
//! rdil-core and rdil-render hold of it (`pacing::FrameSchedule`, `draw::FrameDamage`): the
//! once-a-second frame log, the per-frame pace trace and the debug switches.
//!
//! Each was written once per host, under names of the host's own. They are here once, so
//! the same log lines and the same switch names mean the same thing on a phone and on a
//! desktop, and a script that reads one reads the other. A host hands in what is the
//! platform's: where a line goes is `rdil_core::log`'s sink, and how a switch's value is
//! asked for by name is a function it gives [`Switches::read`].

use crate::Cx;
use crate::phase::{self, Phase};
use rdil_core::text::fixed;
use rdil_core::pacing::FrameSchedule;
use rdil_render::draw::{DrawCmd, DrawIdx, DrawList, DrawVert};

// ---- a turn of the loop with nothing to draw into ----

/// What arrived off the frame thread, run with no frame to follow it -- a window
/// minimised, hidden or covered, an activity off screen: posted work, the frame tasks, the
/// inspector's requests (a debug build) and the timers that are due. No screen is built.
/// Answers what they asked for next (`Cx::frame_wanted_in`). Every host had this written
/// out, and each a little differently (DIL's run_tasks_only).
pub fn run_tasks_only(cx: &mut Cx, screen: Option<&mut (dyn crate::registry::AnyComponent + '_)>) -> Option<f64> {
    rdil_core::post::run_posted(cx);
    rdil_core::frame::run_frame_tasks(cx);
    crate::inspect::frame(cx, screen);
    rdil_core::timer::run_due_timers(cx);
    rdil_core::post::run_posted(cx); // what a timer posted
    cx.frame_wanted_in()
}

/// When tasks that asked for `wanted` are looked at again, on the clock `now` is of: "the
/// next frame" a refresh `period` later, not at once -- at once had the loop spin a core
/// for as long as there was nothing to draw into; a time, at that time.
pub fn tasks_due_at(wanted: Option<f64>, now: f64, period: f64) -> f64 {
    wanted.map_or(rdil_core::pacing::NEVER, |ms| now + (ms / 1000.0).max(period))
}

/// [`run_tasks_only`], and the schedule left as that leaves it: nothing owed but what the
/// tasks asked for.
pub fn idle_frame(cx: &mut Cx, screen: Option<&mut (dyn crate::registry::AnyComponent + '_)>, sched: &mut FrameSchedule, now: f64, period: f64) {
    let wanted = run_tasks_only(cx, screen);
    sched.take_idle(wanted, now, period);
}

/// A 24-bit BMP of top-down RGB rows -- what every host's read-back answers, and what
/// --shot writes: the same bytes on every host, so a picture from one compares with
/// another's. False when `rgb` is short or the file cannot be written.
pub fn write_bmp(path: &str, rgb: &[u8], w: i32, h: i32) -> bool {
    if w <= 0 || h <= 0 || rgb.len() < w as usize * h as usize * 3 {
        return false;
    }
    let (wu, hu) = (w as usize, h as usize);
    let stride = (wu * 3 + 3) & !3;
    let size = stride * hu;
    let mut out = Vec::with_capacity(54 + size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    // bottom row first, as the format wants; blue first
    for y in (0..hu).rev() {
        for px in rgb[y * wu * 3..(y + 1) * wu * 3].as_chunks::<3>().0 {
            out.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        out.resize(out.len() + stride - wu * 3, 0);
    }
    std::fs::write(path, out).is_ok()
}

// ---- the frame log ----------------------------------------------------------------------------------------

/// Why a frame was built: a posted task woke the loop, a message or an input event did, a
/// time came due, the frame before asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Post,
    Msg,
    Due,
    Asked,
}

/// Once a second in which frames were made, under "dilframe" (DIL's tag, so the same
/// scripts read both), what they did -- the same lines from every host:
///
/// - `built N (ms, max: post msg due asked) | fast N refused N | shown N (ms) skipped N |
///   fast damage draw ms`: `built` is every screen built, with its time and why; `fast` the
///   fast frames drawn and `refused` those tried and refused; `shown` the frames put on
///   screen and `skipped` those that changed nothing.
/// - `frames N slow N build avg max gpu max swap max cpu max | partial N skipped N drawn P%
///   of the screen | fast N | built N (ms) woke due asked refused`: the frames shown --
///   `slow` those over 12 ms before the swap, the worst build, submit and swap, how many
///   were drawn only where they changed and how much of the screen that was.
/// - `pace:` the divisor, and how far the frames' dts moved the animations.
/// - the steps and phases per build (`phase`).
///
/// Off (the `frames` switch), nothing is counted.
#[derive(Debug, Default)]
pub struct FrameLog {
    pub on: bool,
    /// The `force` switch: every frame built, so a build's cost can be split with nothing
    /// touched. 1 = as it is (caches kept, an unchanged frame not drawn), 2 = and drawn
    /// whole, 3 = and every layout and recording thrown away first (a build from scratch).
    pub force: i32,
    /// when this second began (ms); 0 before the first
    window: f64,
    built: i32,
    why: [i32; 4],
    fast: i32,
    refused: i32,
    shown: i32,
    skipped: i32,
    /// over 12 ms before the swap
    slow: i32,
    partial: i32,
    build_ms: f64,
    build_max: f64,
    /// submit and swap, and the submit alone
    draw_ms: f64,
    gpu_ms: f64,
    damage_ms: f64,
    fast_ms: f64,
    gpu_max: f64,
    swap_max: f64,
    cpu_max: f64,
    shown_build: f64,
    shown_build_max: f64,
    /// the share of the screen drawn, summed
    area: f64,
    verts: usize,
    cmds: usize,
    divisor: u32,
    dt_ms: f64,
}

impl FrameLog {
    /// What the switches say (after [`Switches::read`]).
    pub fn set(&mut self, s: &Switches) {
        if self.on != s.frames {
            self.on = s.frames;
            phase::set_on(self.on);
        }
        self.force = s.force;
    }

    /// The top of a built frame: mode 3 throws the layouts and recordings away first.
    pub fn before_build(&self, tree: &mut crate::Tree) {
        if self.force >= 3 {
            tree.relayout_all();
            tree.repaint_all();
        }
        phase::begin();
    }

    pub fn built(&mut self, ms: f64, why: Why, dl: &DrawList) {
        if !self.on {
            return;
        }
        self.built += 1;
        self.build_ms += ms;
        self.build_max = self.build_max.max(ms);
        self.why[why as usize] += 1;
        self.verts += dl.vertices().len();
        self.cmds += dl.commands().len();
    }

    /// A fast frame was tried: drawn (`taken`), or refused.
    pub fn fast_frame(&mut self, ms: f64, taken: bool) {
        if !self.on {
            return;
        }
        self.fast_ms += ms;
        if taken {
            self.fast += 1;
        } else {
            self.refused += 1;
        }
    }

    pub fn damage(&mut self, ms: f64) {
        if self.on {
            self.damage_ms += ms;
        }
    }

    pub fn skipped(&mut self) {
        if self.on {
            self.skipped += 1;
        }
    }

    /// A frame shown: its build (0 for a fast one), its submit and its swap or present, in
    /// ms; whether only its damage was drawn, and how much of the screen that was.
    pub fn shown(&mut self, build: f64, gpu: f64, present: f64, partial: bool, share: f64) {
        if !self.on {
            return;
        }
        self.shown += 1;
        self.gpu_ms += gpu;
        self.draw_ms += gpu + present;
        self.gpu_max = self.gpu_max.max(gpu);
        self.swap_max = self.swap_max.max(present);
        self.shown_build += build;
        self.shown_build_max = self.shown_build_max.max(build);
        self.cpu_max = self.cpu_max.max(build + gpu);
        if build + gpu > 12.0 {
            self.slow += 1;
        }
        if partial {
            self.partial += 1;
        }
        self.area += share;
    }

    /// How the frame was paced: the divisor, and how far its dt moved the animations.
    pub fn paced(&mut self, divisor: u32, dt_ms: f64) {
        if self.on {
            self.divisor = divisor;
            self.dt_ms += dt_ms;
        }
    }

    /// Once a frame, at its end: the lines of a second with frames in it.
    pub fn tick(&mut self, now_ms: f64) {
        if !self.on {
            self.window = 0.0;
            return;
        }
        if self.window == 0.0 {
            self.window = now_ms;
        }
        if now_ms - self.window < 1000.0 {
            return;
        }
        let st = phase::take();
        let line = |text: String| rdil_core::log::info("dilframe", &text);
        if self.built > 0 || self.fast > 0 || self.shown > 0 || self.skipped > 0 {
            let [post, msg, due, asked] = self.why;
            line(format!(
                "built {} ({} ms, max {}: post {post} msg {msg} due {due} asked {asked}) | fast {} refused {} | shown {} ({} ms) skipped {} | fast {} damage {} draw {} ms",
                self.built,
                fixed(self.build_ms, 1),
                fixed(self.build_max, 2),
                self.fast,
                self.refused,
                self.shown,
                fixed(self.draw_ms, 1),
                self.skipped,
                fixed(self.fast_ms, 1),
                fixed(self.damage_ms, 1),
                fixed(self.gpu_ms, 1)
            ));
            let n = f64::from(self.shown.max(1));
            line(format!(
                "frames {} slow {} build avg {} max {} gpu max {} swap max {} cpu max {} | partial {} skipped {} drawn {}% of the screen | fast {} | built {} ({} ms) woke {} due {due} asked {asked} refused {}",
                self.shown,
                self.slow,
                fixed(self.shown_build / n, 2),
                fixed(self.shown_build_max, 2),
                fixed(self.gpu_max, 2),
                fixed(self.swap_max, 2),
                fixed(self.cpu_max, 2),
                self.partial,
                self.skipped,
                fixed(if self.shown > 0 { 100.0 * self.area / n } else { 0.0 }, 0),
                self.fast,
                self.built,
                fixed(self.build_ms, 1),
                post + msg,
                self.refused
            ));
            // (a line of its own: what reads the ones above goes on reading them)
            line(format!("pace: every {} refresh(es), animations moved {} ms in {} ms", self.divisor.max(1), fixed(self.dt_ms, 0), fixed(now_ms - self.window, 0)));
        }
        if self.built > 0 && st.builds > 0 {
            let b = f64::from(st.builds);
            let steps: String = phase::NAMES.iter().zip(st.ms).map(|(n, ms)| format!(" {n} {}", fixed(ms / b, 3))).collect();
            line(format!("steps per build (ms):{steps}"));
            let one = |p: Phase| st.ms[p as usize] / b;
            let built = f64::from(self.built);
            line(format!(
                "phases per build: build {} = input {} layout {} paint {} end {} | damage {} draw {} ms per shown | verts {} cmds {} per end",
                fixed(self.build_ms / built, 3),
                fixed(one(Phase::Input), 3),
                fixed(st.layout_ms / b, 3),
                fixed(one(Phase::Render), 3),
                fixed(one(Phase::End), 3),
                fixed(self.damage_ms / f64::from(self.built + self.fast), 3),
                fixed(if self.shown > 0 { self.gpu_ms / f64::from(self.shown) } else { 0.0 }, 3),
                self.verts / self.built as usize,
                self.cmds / self.built as usize
            ));
        }
        *self = FrameLog { on: self.on, force: self.force, window: now_ms, ..FrameLog::default() };
    }
}

/// One line a frame, under the host's own tag, while the `pace` switch is on: how long
/// after the one before it began, its dt, whether the loop waited for the display first,
/// what became of it (shown, fast, skipped) and how long its swap or present took.
#[derive(Clone, Copy, Debug, Default)]
pub struct PaceTrace {
    pub on: bool,
    prev: f64,
}

/// One frame, as [`PaceTrace::frame`] says it.
#[derive(Clone, Copy, Debug)]
pub struct Paced<'a> {
    /// when it began, seconds
    pub start: f64,
    pub dt: f32,
    /// the loop waited for the display before it
    pub waited: bool,
    pub what: &'a str,
    pub present_ms: f64,
    pub next: bool,
    pub held: bool,
}

impl PaceTrace {
    pub fn frame(&mut self, tag: &str, f: Paced<'_>) {
        if !self.on {
            return;
        }
        rdil_core::log::info(
            tag,
            &format!(
                "pace +{:>6} ms dt {:>6} {} {:<7} present {:>5} ms{}{}",
                fixed((f.start - self.prev) * 1000.0, 2),
                fixed(f64::from(f.dt) * 1000.0, 2),
                if f.waited { "waited" } else { "nowait" },
                f.what,
                fixed(f.present_ms, 2),
                if f.next { " next" } else { "" },
                if f.held { " held" } else { "" }
            ),
        );
        self.prev = f.start;
    }
}

// ---- the debug switches -------------------------------------------------------------------------------------

const NAMES: [&str; 12] = ["frames", "force", "pace", "partial", "divisor", "fast", "cache", "dyncache", "layout", "flick", "theme", "mem"];

/// What a device check or a measurement turns on and off, by one name each on every host.
/// A host hands [`Switches::read`] its way of asking for a value by name -- a system
/// property `debug.dil.<name>` on Android (`adb shell setprop`, read while the app runs),
/// an environment variable `DIL_<NAME>` on a desktop (read as the app starts) -- and gets
/// the same thing done:
///
/// - `frames 1`: the frame log, a few lines a second under "dilframe"
/// - `force 1|2|3`: every frame built; 2 and drawn whole; 3 and every layout and recording
///   thrown away first ([`FrameLog::force`])
/// - `pace 1`: a line a frame, how it was paced ([`PaceTrace`])
/// - `partial 0`: whole frames instead of only what changed (P14)
/// - `fast 0`: every frame built, even a spinner's
/// - `divisor 0`: a frame for every refresh whatever the frames cost (`FrameDivisor`)
/// - `cache 0`: every subtree painted every frame, none from a recording
/// - `dyncache 0`: only the subtrees the compiler proved static kept
/// - `layout 0`: the whole tree laid out on every pass
/// - `flick 1`: every Flickable's motion, to the host's `flick` sink
/// - `theme dark|light`: `Theme.dark` from outside
/// - `mem <anything>`: a line of what rdil holds, under "dilmem" (`mem_changed`, for the
///   host, which knows the heap's figure: [`log_memory`])
///
/// A value is acted on when it changes, so `read` may be called every frame.
#[derive(Debug)]
pub struct Switches {
    pub frames: bool,
    /// its number: 2 and 3 are a host's probes
    pub frames_level: i32,
    pub force: i32,
    pub pace: bool,
    pub partial: bool,
    pub divisor: bool,
    /// set by read() when the value moved; the host acts and clears it
    pub mem_changed: bool,
    /// where `flick 1` sends its lines
    pub flick: Option<fn(&str)>,
    last: [String; NAMES.len()],
}

impl Default for Switches {
    fn default() -> Switches {
        Switches { frames: false, frames_level: 0, force: 0, pace: false, partial: true, divisor: true, mem_changed: false, flick: None, last: Default::default() }
    }
}

impl Switches {
    /// `get`: the switch's value by its name, "" when it is not set.
    pub fn read(&mut self, cx: &mut Cx, get: impl Fn(&str) -> String) {
        for (i, name) in NAMES.iter().enumerate() {
            let v = get(name);
            if v == self.last[i] {
                continue;
            }
            self.last[i].clone_from(&v);
            let on = !v.starts_with('0');
            let set = !v.is_empty() && on;
            match *name {
                "frames" => {
                    self.frames_level = v.trim().parse().unwrap_or(i32::from(set));
                    self.frames = set;
                }
                "force" => self.force = v.trim().parse().unwrap_or(0),
                "pace" => self.pace = set,
                "partial" => self.partial = on,
                "divisor" => self.divisor = on,
                "flick" => cx.tree.set_flick_trace(if set { self.flick } else { None }),
                _ if v.is_empty() => {}
                "fast" => cx.tree.set_fast_frames(on),
                "cache" => cx.tree.set_paint_caching(on),
                "dyncache" => cx.tree.set_dynamic_paint_caching(on),
                "layout" => cx.tree.set_incremental_layout(on),
                "theme" => {
                    if v == "dark" || v == "light" {
                        crate::screen::set_theme_dark(cx, v == "dark");
                    }
                }
                _ => self.mem_changed = true,
            }
        }
    }
}

/// The `mem` switch's line, under "dilmem": what rdil itself holds on the CPU side,
/// besides what the system's own tools see from outside (GPU memory, the whole heap).
/// `malloc_in_use`: the heap's bytes in use, where the host can say.
pub fn log_memory(cx: &Cx, dl: &DrawList, malloc_in_use: Option<usize>) {
    let a = rdil_render::font::atlas_stats();
    let (v, i, c) = (dl.vertices().len(), dl.indices().len(), dl.commands().len());
    let draw = v * size_of::<DrawVert>() + i * size_of::<DrawIdx>() + c * size_of::<DrawCmd>();
    let heap = malloc_in_use.map(|b| format!(" | malloc in use {b} B")).unwrap_or_default();
    rdil_core::log::info(
        "dilmem",
        &format!(
            "items {} | draw list {draw} B ({v} vtx, {i} idx, {c} cmds) | atlas {} pages {}x{} = {} B, {} glyphs, {} faces | recordings {} B{heap}",
            cx.tree.item_count(),
            a.pages,
            a.page_w,
            a.page_h,
            a.pages as usize * a.page_w as usize * a.page_h as usize,
            a.glyphs,
            a.faces,
            cx.tree.paint_cache_counters().bytes
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_is_acted_on_when_its_value_moves() {
        let mut cx = Cx::new();
        let mut s = Switches::default();
        s.read(&mut cx, |_| String::new());
        assert!(!s.frames && s.partial && s.divisor && s.force == 0 && !s.mem_changed);
        s.read(&mut cx, |n| match n {
            "frames" => "2".into(),
            "force" => "3".into(),
            "partial" | "divisor" => "0".into(),
            "pace" => "1".into(),
            "mem" => "x".into(),
            _ => String::new(),
        });
        assert!(s.frames && s.frames_level == 2 && s.force == 3 && !s.partial && !s.divisor && s.pace && s.mem_changed);
        // unset again: back to what each is by itself
        s.mem_changed = false;
        s.read(&mut cx, |_| String::new());
        assert!(!s.frames && s.partial && s.divisor && s.force == 0 && !s.pace && !s.mem_changed);
    }
}
