//! Frame pacing (DIL's dil_pacing.h): what a host hands a frame as its dt.
//!
//! A host that took dt from the wall clock at the top of its loop carried every wobble of
//! the loop itself: a frame that started 2 ms late and the next 2 ms early read as 18 ms
//! and 14 ms on a 16.7 ms display, and an animation stepped by those jerked visibly. The
//! display does not wobble: a frame shows at a vsync, and the time between two shown
//! frames is a whole number of refresh periods.
//!
//! So: where the host knows the vsync a frame is for (AChoreographer on Android), dt runs
//! from vsync to vsync. Elsewhere (Windows too: DWM's vblank time goes stale when DWM is
//! not composing, so only its period is used), and as the fallback, the wall-clock dt is
//! snapped to the nearest whole number of periods when it is within a fifth of one -- the
//! period the host was told, or one learned from the frames themselves. Anything else (the
//! first frame after an idle spell, a long stall) is passed through as it was.
//!
//! Free of platform code: each host feeds it what it has.

const SAMPLES: usize = 15;

#[derive(Clone, Debug, Default)]
pub struct FramePacer {
    period: f64,
    last: f64,
    last_was_vsync: bool,
    samples: [f64; SAMPLES],
    n: usize,
}

impl FramePacer {
    pub fn new() -> FramePacer {
        FramePacer::default()
    }

    /// The display's refresh period in seconds, when the host knows it.
    pub fn set_period(&mut self, seconds: f64) {
        if seconds > 0.002 && seconds < 0.1 {
            self.period = seconds;
        }
    }

    pub fn period(&self) -> f64 {
        if self.period > 0.0 { self.period } else { self.learned() }
    }

    /// This frame's dt. `now` is the wall clock (seconds); `vsync`, when not 0, is the time
    /// of the vsync this frame is drawn for, on the same clock.
    pub fn step(&mut self, now: f64, vsync: f64) -> f32 {
        // A vsync time is used when it is a plausible one for this frame.
        let have_v = vsync > 0.0 && (vsync - now).abs() < 0.1;
        let t = if have_v { vsync } else { now };
        let mut dt = if self.last > 0.0 { t - self.last } else { 1.0 / 60.0 };
        let from_v = have_v && self.last_was_vsync;
        self.last_was_vsync = have_v;
        if dt > 0.0 {
            self.last = t;
        } else if from_v {
            // A second frame for a vsync already counted: the host drew again before the
            // next vsync's time came. It shows a period after the last frame, so it is
            // given that period -- and the period is kept in last, so the next vsync's
            // step does not count it again. The clock runs ahead of the vsyncs by a period
            // at most; a third frame for the same vsync takes next to no time.
            let p = if self.period() > 0.0 { self.period() } else { 1.0 / 60.0 };
            dt = if self.last - t < 0.5 * p { p } else { 1e-4 };
            self.last += dt;
        } else {
            dt = 1.0 / 240.0; // two wall-clock frames at one instant
            self.last = t;
        }

        // Learn the period from plausible single steps.
        if dt > 0.004 && dt < 0.05 {
            self.samples[self.n % SAMPLES] = dt;
            self.n += 1;
        }

        // Vsync to vsync is already whole periods (to the clock's jitter); a wall-clock
        // step is snapped when close to some.
        let p = self.period();
        if p > 0.0 && dt < 4.5 * p {
            let k = (dt / p + 0.5).floor();
            if k >= 1.0 && (dt - k * p).abs() < 0.2 * p {
                dt = k * p;
            }
        }
        dt as f32
    }

    /// The median of the recent plausible steps, once there are enough.
    fn learned(&self) -> f64 {
        let n = self.n.min(SAMPLES);
        if n < 8 {
            return 0.0;
        }
        let mut v = self.samples;
        // insertion sort, as DIL's (the median of up to 15)
        for i in 1..n {
            let mut j = i;
            while j > 0 && v[j - 1] > v[j] {
                v.swap(j - 1, j);
                j -= 1;
            }
        }
        v[n / 2]
    }
}

/// Frames that cannot keep up with the display (DIL's FrameDivisor).
///
/// A frame that takes longer to make than a refresh period cannot be shown at every
/// refresh, whatever the swap chain is told: some frames stay up for one refresh and some
/// for two, in no order, and an animation looks rough -- far rougher than the same
/// animation shown evenly at half the rate (DIL measured it on a 180 Hz display,
/// tools/dil-pacing/win_vsync_probe.cpp: 15-25% of frames a period off once a frame costs
/// more than the period).
///
/// So the host shows each frame for `divisor()` refreshes -- a present with that sync
/// interval -- and steps its animations by as many periods, where 1 is every refresh and 2
/// is every other one. This picks the divisor from what the frames cost: up when their
/// average no longer fits, down again when it would fit the smaller one with room to
/// spare, each only after a run of frames that say so (a page that takes long to appear
/// once is not a reason to halve the rate, and a divisor that flapped would itself be a
/// bump).
#[derive(Clone, Debug)]
pub struct FrameDivisor {
    k: u32,
    avg: f64,
    over: u32,
    under: u32,
}

impl Default for FrameDivisor {
    fn default() -> FrameDivisor {
        FrameDivisor { k: 1, avg: 0.0, over: 0, under: 0 }
    }
}

impl FrameDivisor {
    /// the most refreshes DXGI holds a frame for
    pub const MAX: u32 = 4;
    /// how much of the average each frame is
    const BLEND: f64 = 0.06;
    /// of k periods: the most a frame may cost
    const FITS: f64 = 0.92;
    /// of k - 1 periods: little enough to go back
    const ROOM: f64 = 0.72;
    /// frames in a row before going up, and before coming back down
    const UP_AFTER: u32 = 8;
    const DOWN_AFTER: u32 = 40;

    pub fn new() -> FrameDivisor {
        FrameDivisor::default()
    }

    pub fn divisor(&self) -> u32 {
        self.k
    }

    /// What the frames have cost lately, in seconds (0 before the first).
    pub fn average(&self) -> f64 {
        self.avg
    }

    /// The frame just made cost `cost` seconds of its thread (to build and draw, without
    /// any wait for the display), on a display of `period`. Answers the divisor for the
    /// frames from here on.
    pub fn frame(&mut self, cost: f64, period: f64) -> u32 {
        self.frame_with(cost, period, Self::FITS)
    }

    /// [`FrameDivisor::frame`] with `fits`: the most a frame may cost, as a part of the k
    /// periods it is shown for, before the next divisor is taken. A host whose frames go
    /// through a compositor that wants them early (Windows: DWM) keeps the default; one
    /// that starts each frame at a vsync and hands it straight to the display (Android)
    /// still shows a frame that took all but the whole period at the next vsync, and says 1.
    pub fn frame_with(&mut self, cost: f64, period: f64, fits_part: f64) -> u32 {
        if period.is_nan() || period <= 0.0 || cost.is_nan() || cost < 0.0 {
            return self.k;
        }
        // One long frame counts for no more than what would move the divisor two up, and
        // the average starts from nothing: an app's first frames (its fonts, its first
        // page) are not what its frames cost.
        let c = cost.min(f64::from(self.k + 2) * period);
        self.avg += Self::BLEND * (c - self.avg);
        let fits = fits_part * f64::from(self.k) * period;
        // (the same margin under `fits` whatever that is)
        let room = (Self::ROOM + fits_part - Self::FITS) * f64::from(self.k - 1) * period;
        if self.k < Self::MAX && self.avg > fits {
            self.under = 0;
            self.over += 1;
            if self.over >= Self::UP_AFTER {
                self.k += 1;
                self.over = 0;
            }
        } else if self.k > 1 && self.avg < room {
            self.over = 0;
            self.under += 1;
            if self.under >= Self::DOWN_AFTER {
                self.k -= 1;
                self.under = 0;
            }
        } else {
            self.over = 0;
            self.under = 0;
        }
        self.k
    }

    /// The display changed (another monitor, another rate): from the start.
    pub fn reset(&mut self) {
        *self = FrameDivisor::default();
    }
}

// ---- what every host does with a divisor ----
//
// (DIL's dil_host_loop.h: divisor_period, frame_in_run, note_frame_cost.) The Android and
// the Windows host each had these written out, a little differently; the Linux host has
// them from here.

/// The display's refresh period as the window system says it, noted in `refresh`: another
/// display or another rate (more than a twentieth off), and what the frames cost is judged
/// afresh.
pub fn divisor_period(divisor: &mut FrameDivisor, refresh: &mut f64, period: f64) {
    if period.is_nan() || period <= 0.0 {
        return;
    }
    if *refresh > 0.0 && (period - *refresh).abs() > 0.05 * *refresh {
        divisor.reset();
    }
    *refresh = period;
}

/// Whether a frame begun `since_last` seconds after the one before it is one of a run (an
/// animation, a drag) -- what the divisor is judged by: a frame on its own, after a quiet
/// spell, says nothing about whether frames can keep up. Frames a tenth of a second apart
/// are a run; so are frames `divisor` refreshes apart, however long that is -- at 30 Hz
/// shown every third refresh they are 100 ms apart, and with only the tenth of a second
/// none of them counted: a divisor once taken was never judged again, and stayed.
pub fn frame_in_run(since_last: f64, refresh: f64, divisor: u32) -> bool {
    let apart = (f64::from(divisor.max(1)) + 1.5) * refresh.max(0.0);
    since_last < apart.max(0.1)
}

/// A frame of a run took `seconds` of its thread to make (without the present, and without
/// any wait for the display): the divisor judged again, and a change of it said in the log
/// under `tag`. `fits_part`: [`FrameDivisor::frame_with`]'s, None for the default.
pub fn note_frame_cost(divisor: &mut FrameDivisor, in_run: bool, refresh: f64, seconds: f64, fits_part: Option<f64>, tag: &str) {
    if !in_run || refresh <= 0.0 {
        return;
    }
    let was = divisor.divisor();
    let now = match fits_part {
        Some(part) => divisor.frame_with(seconds, refresh, part),
        None => divisor.frame(seconds, refresh),
    };
    if now != was {
        use crate::text::fixed;
        crate::log::info(tag, &format!("frames are shown every {now} refresh(es) now: they take {} ms, a refresh is {} ms", fixed(divisor.average() * 1000.0, 1), fixed(refresh * 1000.0, 1)));
    }
}

/// From `now` until `until`, in whole milliseconds rounded up: what a loop's wait takes.
pub fn ms_until(until: f64, now: f64) -> u32 {
    ((until - now) * 1000.0).clamp(0.0, 3_600_000.0).ceil() as u32
}

// ---- when a frame is due ---------------------------------------------------------------------------------

/// No time at all: what `at` is while nothing asked to be woken.
pub const NEVER: f64 = f64::INFINITY;

/// Render on demand, as every host does it (DIL's dil_host_loop.h, FrameSchedule). A frame
/// is drawn when something marked the screen dirty -- input, a lifecycle or configuration
/// change, a new window, work finished on another thread -- or when the last frame asked
/// for one: `next` as soon as the display can show it, or by the time `at` (seconds on the
/// host's clock, [`NEVER`] for none). Otherwise the loop sleeps and nothing runs.
///
/// How a host sleeps and what it draws into are the platform's; when a frame is due, how
/// long the loop may sleep and what a frame's wants become were the same code written once
/// per host, and are here once.
#[derive(Clone, Debug)]
pub struct FrameSchedule {
    pub dirty: bool,
    pub next: bool,
    pub at: f64,
    /// A frame that changed nothing on screen is not shown, and showing it is what held
    /// the loop to the display: an animation nobody can see then rebuilt the screen back
    /// to back, a whole core. So a skipped frame that wants the next holds it -- until this
    /// time, or until the display's next beat where the host hears them.
    pub hold_until: f64,
    /// a count the host moves on at each vsync it is told of; left alone, only the time
    /// counts
    pub beat: u32,
    hold_beat: u32,
    /// only fast animations asked for the next frame, and the size the last full frame was
    /// built for
    pub fast_next: bool,
    pub fast_fb: (i32, i32),
}

impl Default for FrameSchedule {
    fn default() -> FrameSchedule {
        FrameSchedule { dirty: true, next: false, at: NEVER, hold_until: 0.0, beat: 0, hold_beat: 0, fast_next: false, fast_fb: (0, 0) }
    }
}

impl FrameSchedule {
    pub fn new() -> FrameSchedule {
        FrameSchedule::default()
    }

    pub fn held(&self, now: f64) -> bool {
        self.hold_until > 0.0 && self.beat == self.hold_beat && now < self.hold_until
    }

    /// The time a frame asked to be woken at has come.
    pub fn timed(&self, now: f64) -> bool {
        self.at < NEVER && now >= self.at
    }

    pub fn due(&self, now: f64) -> bool {
        self.dirty || (self.next && !self.held(now)) || self.timed(now)
    }

    pub fn hold(&mut self, until: f64) {
        self.hold_until = until;
        self.hold_beat = self.beat;
    }

    pub fn release(&mut self) {
        self.hold_until = 0.0;
    }

    /// How long the loop may sleep, exactly, in seconds: 0 for not at all, None for no
    /// limit.
    pub fn sleep_seconds(&self, now: f64) -> Option<f64> {
        if self.dirty {
            return Some(0.0);
        }
        // held after a skipped frame: until the hold runs out, never past `at`
        let until = if !self.next {
            self.at
        } else if self.held(now) {
            self.hold_until
        } else {
            return Some(0.0);
        };
        let soonest = until.min(self.at);
        if soonest >= NEVER {
            return None;
        }
        Some((soonest - now).max(0.0))
    }

    /// The same in whole milliseconds, rounded up; None for no limit.
    pub fn sleep_ms(&self, now: f64) -> Option<u32> {
        self.sleep_seconds(now).map(|s| ms_until(now + s, now))
    }

    /// Whether this frame may be a fast one: only fast animations asked for it, nothing
    /// woke the loop or came due, and the target is the size the list was built for.
    /// (`blocked`: whatever else of the host's rules it out -- a per-frame callback, a
    /// scripted check.)
    pub fn may_fast(&self, woken: bool, due_now: bool, fb: (i32, i32), blocked: bool) -> bool {
        self.fast_next && !woken && !due_now && !blocked && fb == self.fast_fb
    }

    /// What a frame asked of the next: `wanted` is in how many ms the runtime wants one
    /// (the Cx's frame_wanted_in(): half a ms or less is "the next frame"), `fast_only`
    /// whether only fast animations asked.
    pub fn take(&mut self, wanted: Option<f64>, fast_only: bool, now: f64) {
        self.fast_next = fast_only;
        (self.next, self.at) = match wanted {
            Some(ms) if ms <= 0.5 => (true, NEVER),
            Some(ms) => (false, now + ms / 1000.0),
            None => (false, NEVER),
        };
    }

    /// The same after a fast frame: `at` stays the last full frame's, unless something
    /// sooner was asked.
    pub fn take_fast(&mut self, wanted: Option<f64>, fast_only: bool, now: f64) {
        let at = self.at;
        self.take(wanted, fast_only, now);
        self.at = self.at.min(at);
    }

    /// What the frame tasks asked for with nothing to draw into (a window minimised, an
    /// activity off screen): "the next frame" is looked at again `period` later, not at
    /// once -- returning with `next` set had the loop spin a core for as long as the window
    /// was down.
    pub fn take_idle(&mut self, wanted: Option<f64>, now: f64, period: f64) {
        self.dirty = false;
        self.next = false;
        self.fast_next = false;
        self.hold_until = 0.0;
        self.at = wanted.map_or(NEVER, |ms| now + (ms / 1000.0).max(period));
    }

    /// Nothing to draw into and nothing run either: asked again by whatever gives the
    /// target a size. (A past `at` left standing had the loop come straight back, a wake a
    /// vsync for as long as it lasted.)
    pub fn drop_wants(&mut self) {
        self.dirty = false;
        self.next = false;
        self.fast_next = false;
        self.hold_until = 0.0;
        self.at = NEVER;
    }

    /// What was asked for between frames -- by code run from a message, a command or a
    /// callback rather than from a frame (`wanted` as for [`FrameSchedule::take`]). Without
    /// it nothing drew what such code changed until something else woke the loop.
    pub fn asked_between_frames(&mut self, wanted: Option<f64>, now: f64) {
        match wanted {
            Some(ms) if ms <= 0.5 => self.next = true,
            Some(ms) => self.at = self.at.min(now + ms / 1000.0),
            None => {}
        }
    }
}

/// A present that failed, or showed nothing, for a reason the next frame may not mend: how
/// long the next try waits, in seconds. The first is at once (a device made again is drawn
/// with straight away), the next few a tenth of a second apart, and from then on a second
/// -- never back to back, which spent a core for as long as it went on, and never given up
/// on, since the window is still there to be drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct PresentRetry {
    fails: u32,
}

impl PresentRetry {
    pub fn shown(&mut self) {
        self.fails = 0;
    }

    /// How many have failed in a row.
    pub fn fails(&self) -> u32 {
        self.fails
    }

    pub fn failed(&mut self) -> f64 {
        self.fails += 1;
        match self.fails {
            1 => 0.0,
            2..=4 => 0.1,
            _ => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a 180 Hz display: the hard case
    const R: f64 = 1.0 / 180.0;

    #[test]
    fn frames_a_divisor_apart_are_a_run_at_any_rate() {
        // 60 Hz, every refresh: a tenth of a second is the measure
        assert!(frame_in_run(0.017, 1.0 / 60.0, 1));
        assert!(!frame_in_run(0.25, 1.0 / 60.0, 1));
        // 30 Hz, every third refresh: 100 ms apart, and still a run
        assert!(frame_in_run(0.1, 1.0 / 30.0, 3));
        assert!(!frame_in_run(0.2, 1.0 / 30.0, 3));
        // no period known: the tenth of a second alone
        assert!(frame_in_run(0.05, 0.0, 1));
    }

    #[test]
    fn another_rate_starts_the_divisor_again() {
        let (mut d, mut refresh) = (FrameDivisor::new(), 0.0);
        divisor_period(&mut d, &mut refresh, R);
        settle(&mut d, 1.5 * R, 600);
        assert!(d.divisor() > 1);
        divisor_period(&mut d, &mut refresh, R * 1.01); // the same display, measured again
        assert!(d.divisor() > 1);
        divisor_period(&mut d, &mut refresh, 1.0 / 60.0);
        assert_eq!((d.divisor(), refresh), (1, 1.0 / 60.0));
        divisor_period(&mut d, &mut refresh, 0.0); // not known: left as it was
        assert_eq!(refresh, 1.0 / 60.0);
    }

    #[test]
    fn a_wait_is_whole_milliseconds_rounded_up() {
        assert_eq!(ms_until(1.0101, 1.0), 11);
        assert_eq!(ms_until(0.5, 1.0), 0);
        assert_eq!(ms_until(f64::INFINITY, 1.0), 3_600_000);
    }

    /// `frames` frames of `cost`; how many times the divisor changed.
    fn settle(d: &mut FrameDivisor, cost: f64, frames: usize) -> u32 {
        let (mut changes, mut was) = (0, d.divisor());
        for _ in 0..frames {
            let now = d.frame(cost, R);
            changes += u32::from(now != was);
            was = now;
        }
        changes
    }

    #[test]
    fn frames_that_fit_a_period_are_shown_every_refresh() {
        for part in [0.05, 0.5, 0.85] {
            let mut d = FrameDivisor::new();
            settle(&mut d, part * R, 600);
            assert_eq!(d.divisor(), 1, "{part} of a period");
        }
    }

    #[test]
    fn slow_frames_get_the_first_divisor_they_fit_and_keep_it() {
        for (part, want) in [(1.05, 2), (1.5, 2), (2.2, 3), (3.2, 4), (7.0, 4)] {
            let mut d = FrameDivisor::new();
            let changes = settle(&mut d, part * R, 900);
            assert_eq!((d.divisor(), changes), (want, want - 1), "{part} periods");
        }
    }

    #[test]
    fn long_first_frames_and_a_stall_change_nothing() {
        let mut d = FrameDivisor::new();
        for _ in 0..3 {
            d.frame(40.0 * R, R);
        }
        assert_eq!((settle(&mut d, 0.3 * R, 300), d.divisor()), (0, 1));
        d.frame(30.0 * R, R);
        assert_eq!((settle(&mut d, 0.4 * R, 200), d.divisor()), (0, 1));
    }

    #[test]
    fn spiky_frames_under_a_period_on_average_stay_at_every_refresh() {
        let mut d = FrameDivisor::new();
        let mut seed = 12345u32;
        for _ in 0..20000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // 0.18..1.26 of a period, 0.72 on average
            let cost = (0.18 + 1.08 * f64::from(seed >> 8) / f64::from(1u32 << 24)) * R;
            assert_eq!(d.frame(cost, R), 1);
        }
    }

    #[test]
    fn goes_up_and_comes_back_once_each_and_does_not_flap() {
        let mut d = FrameDivisor::new();
        assert_eq!((settle(&mut d, 1.5 * R, 300), d.divisor()), (1, 2));
        // wandering under and over the line it went up at
        let mut changes = 0;
        for i in 0..40 {
            changes += settle(&mut d, if i % 2 == 1 { 0.80 } else { 0.95 } * R, 50);
        }
        assert_eq!((changes, d.divisor()), (0, 2));
        assert_eq!((settle(&mut d, 0.2 * R, 300), d.divisor()), (1, 1));
        settle(&mut d, 1.5 * R, 300);
        d.reset();
        assert_eq!((d.divisor(), d.average()), (1, 0.0));
    }

    #[test]
    fn snaps_wall_clock_steps_to_whole_periods() {
        let mut p = FramePacer::new();
        p.set_period(1.0 / 60.0);
        p.step(1.0, 0.0);
        let dt = p.step(1.0 + 0.0185, 0.0);
        assert!((dt as f64 - 1.0 / 60.0).abs() < 1e-6);
        let dt = p.step(1.0 + 0.0185 + 0.031, 0.0);
        assert!((dt as f64 - 2.0 / 60.0).abs() < 1e-6);
    }

    #[test]
    fn a_host_that_starts_at_a_vsync_keeps_every_refresh_up_to_a_whole_period() {
        let mut d = FrameDivisor::new();
        for _ in 0..600 {
            assert_eq!(d.frame_with(0.97 * R, R, 1.0), 1);
        }
        for _ in 0..600 {
            d.frame_with(1.1 * R, R, 1.0);
        }
        assert_eq!(d.divisor(), 2);
    }

    #[test]
    fn a_schedule_sleeps_until_what_is_due() {
        let mut s = FrameSchedule::new();
        assert!(s.due(1.0) && s.sleep_ms(1.0) == Some(0)); // dirty from the start
        s.take(None, false, 1.0);
        s.dirty = false;
        assert!(!s.due(1.0) && s.sleep_ms(1.0).is_none());
        s.take(Some(250.0), false, 1.0);
        assert_eq!(s.sleep_ms(1.0), Some(250));
        assert!(s.due(1.25));
        // "the next frame", held after a frame that changed nothing: a period, or a beat
        s.take(Some(0.0), true, 2.0);
        assert!(s.next && s.fast_next && s.due(2.0));
        s.hold(2.5);
        assert!(!s.due(2.0) && s.sleep_ms(2.0) == Some(500));
        s.beat += 1;
        assert!(s.due(2.0));
        // nothing to draw into: looked at again a period later, not at once
        s.take_idle(Some(0.0), 3.0, 0.016);
        assert!(!s.next && !s.due(3.0) && s.due(3.016));
        s.drop_wants();
        assert!(s.sleep_ms(9.0).is_none());
        s.asked_between_frames(Some(0.0), 9.0);
        assert!(s.due(9.0));
    }

    #[test]
    fn failed_presents_are_tried_again_ever_slower() {
        let mut r = PresentRetry::default();
        assert_eq!([r.failed(), r.failed(), r.failed(), r.failed(), r.failed()], [0.0, 0.1, 0.1, 0.1, 1.0]);
        r.shown();
        assert_eq!(r.failed(), 0.0);
    }

    #[test]
    fn learns_the_period() {
        let mut p = FramePacer::new();
        let mut t = 1.0;
        for _ in 0..12 {
            p.step(t, 0.0);
            t += 0.01;
        }
        assert!((p.period() - 0.01).abs() < 1e-9);
    }
}
