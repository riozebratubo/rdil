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
        if period.is_nan() || period <= 0.0 || cost.is_nan() || cost < 0.0 {
            return self.k;
        }
        // One long frame counts for no more than what would move the divisor two up, and
        // the average starts from nothing: an app's first frames (its fonts, its first
        // page) are not what its frames cost.
        let c = cost.min(f64::from(self.k + 2) * period);
        self.avg += Self::BLEND * (c - self.avg);
        let fits = Self::FITS * f64::from(self.k) * period;
        let room = Self::ROOM * f64::from(self.k - 1) * period;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// a 180 Hz display: the hard case
    const R: f64 = 1.0 / 180.0;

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
