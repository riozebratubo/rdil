//! The frame log (DIL's dil_app_win32.cpp FrameLog), under DIL's tag and switches so the
//! same scripts (tools/scene-graph-measure, tools/r19/frame_times.py) read both:
//!
//! - `DIL_FRAMES=1`: once a second with frames, what they did, under "dilframe": `built`
//!   is every screen built, with its time; `post`, `msg`, `due` and `asked` say why (a
//!   posted task woke the window, a window message did, a timer came due, the frame before
//!   asked); `fast` the fast frames drawn and `refused` those tried and refused; `shown`
//!   the frames presented and `skipped` those that changed nothing. Then the steps and
//!   phases per build (rdil-ui's `phase`).
//! - `DIL_FORCE_BUILD=1|2|3`: every frame built, so a build's cost can be split with no
//!   input. 1 = as it is (caches kept, an unchanged frame not drawn), 2 = and drawn whole,
//!   3 = and every layout and recording thrown away first (a build from scratch).

use rdil_core::text::fixed;
use rdil_ui::phase::{self, Phase};

/// Why a frame was built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    Post,
    Msg,
    Due,
    Asked,
}

#[derive(Debug, Default)]
pub(crate) struct FrameLog {
    pub on: bool,
    /// DIL_FORCE_BUILD
    pub force: i32,
    /// when this second began (ms)
    window: f64,
    built: i32,
    why: [i32; 4],
    pub fast: i32,
    pub refused: i32,
    shown: i32,
    pub skipped: i32,
    build_ms: f64,
    build_max: f64,
    draw_ms: f64,
    pub damage_ms: f64,
    fast_ms: f64,
    verts: usize,
    cmds: usize,
    /// how the frames were paced: the divisor (FrameDivisor) at the last one, and how far
    /// their dts moved the animations
    pub divisor: u32,
    pub dt_ms: f64,
}

fn env_int(name: &str) -> i32 {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

impl FrameLog {
    pub(crate) fn from_env() -> FrameLog {
        let on = std::env::var_os("DIL_FRAMES").is_some();
        phase::set_on(on);
        FrameLog { on, force: env_int("DIL_FORCE_BUILD"), ..FrameLog::default() }
    }

    /// The top of a built frame: mode 3 throws the layouts and recordings away first.
    pub(crate) fn before_build(&self, tree: &mut rdil_ui::Tree) {
        if self.force >= 3 {
            tree.relayout_all();
            tree.repaint_all();
        }
        phase::begin();
    }

    pub(crate) fn built(&mut self, ms: f64, why: Why, dl: &rdil_render::draw::DrawList) {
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

    pub(crate) fn fast_drawn(&mut self, ms: f64) {
        self.fast += 1;
        self.fast_ms += ms;
    }

    pub(crate) fn shown(&mut self, draw_ms: f64) {
        self.shown += 1;
        self.draw_ms += draw_ms;
    }

    /// Once a frame, at its end: a line a second with frames in it.
    pub(crate) fn tick(&mut self, now_ms: f64) {
        if !self.on {
            return;
        }
        if self.window == 0.0 {
            self.window = now_ms;
        }
        if now_ms - self.window < 1000.0 {
            return;
        }
        let st = phase::take();
        if self.built > 0 || self.fast > 0 || self.shown > 0 || self.skipped > 0 {
            let [post, msg, due, asked] = self.why;
            rdil_core::log::info(
                "dilframe",
                &format!(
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
                    fixed(self.draw_ms, 1)
                ),
            );
        }
        // (a line of its own: what reads the one above goes on reading it)
        if self.built > 0 || self.fast > 0 || self.shown > 0 || self.skipped > 0 {
            rdil_core::log::info("dilframe", &format!("pace: every {} refresh(es), animations moved {} ms in {} ms", self.divisor.max(1), fixed(self.dt_ms, 0), fixed(now_ms - self.window, 0)));
        }
        if self.built > 0 && st.builds > 0 {
            let b = f64::from(st.builds);
            let steps: String = phase::NAMES.iter().zip(st.ms).map(|(n, ms)| format!(" {n} {}", fixed(ms / b, 3))).collect();
            rdil_core::log::info("dilframe", &format!("steps per build (ms):{steps}"));
            let one = |p: Phase| st.ms[p as usize] / b;
            let built = f64::from(self.built);
            rdil_core::log::info(
                "dilframe",
                &format!(
                    "phases per build: build {} = input {} layout {} paint {} end {} | damage {} draw {} ms per shown | verts {} cmds {} per end",
                    fixed(self.build_ms / built, 3),
                    fixed(one(Phase::Input), 3),
                    fixed(st.layout_ms / b, 3),
                    fixed(one(Phase::Render), 3),
                    fixed(one(Phase::End), 3),
                    fixed(self.damage_ms / f64::from(self.built + self.fast), 3),
                    fixed(if self.shown > 0 { self.draw_ms / f64::from(self.shown) } else { 0.0 }, 3),
                    self.verts / self.built as usize,
                    self.cmds / self.built as usize
                ),
            );
        }
        *self = FrameLog { on: self.on, force: self.force, window: now_ms, ..FrameLog::default() };
    }
}
