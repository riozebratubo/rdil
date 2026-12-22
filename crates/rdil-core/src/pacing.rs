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

#[cfg(test)]
mod tests {
    use super::*;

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
