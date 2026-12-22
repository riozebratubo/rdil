//! Timers for code (DIL's `dil_after.h`): `after(ms, f)` once, `every(ms, f)` until
//! cancelled. The `Timer` element of a `.dil` is the UI crate's, built on the same clock.
//!
//! A callback runs on the frame thread from `run_due_timers`, which the frame loop calls
//! with the frame's time. It never runs inside another callback's stack. What is due runs
//! in the order it fell due (ties in the order the timers were started). `after(0, f)`
//! means the next frame. A timer started while timers run waits for the next call.
//!
//! Nothing runs while the host draws no frames. What fell due meanwhile runs once on the
//! first frame back: an `every` does not replay the intervals it missed. The host asks
//! for a frame at `ms_until_next`, so an idle app sleeps rather than polls.

use crate::arena::{Arena, Idx};

/// A context that holds timers and knows the time.
pub trait TimerHost: Sized + 'static {
    fn timers(&mut self) -> &mut Timers<Self>;
    fn timers_ref(&self) -> &Timers<Self>;
    /// The frame's time, in milliseconds on a steady clock.
    fn now_ms(&self) -> f64;
}

type Callback<C> = Box<dyn FnMut(&mut C)>;

struct Entry<C> {
    due: f64,
    /// `Some` for `every`.
    interval: Option<f64>,
    /// Taken out while it runs.
    f: Option<Callback<C>>,
    /// The order timers were started in, for ties.
    seq: u64,
}

/// The pending timers.
pub struct Timers<C> {
    arena: Arena<Entry<C>>,
    seq: u64,
}

impl<C> Default for Timers<C> {
    fn default() -> Self {
        Timers { arena: Arena::new(), seq: 0 }
    }
}

impl<C> core::fmt::Debug for Timers<C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Timers({} pending)", self.arena.len())
    }
}

/// Names a timer, to cancel it or ask whether it still waits. `Copy`; one that names a
/// finished or cancelled timer does nothing.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct TimerHandle(Idx<()>);

impl<C: 'static> Timers<C> {
    fn start(&mut self, now: f64, ms: f64, interval: Option<f64>, f: Callback<C>) -> TimerHandle {
        self.seq += 1;
        let idx = self.arena.insert(Entry { due: now + ms.max(0.0), interval, f: Some(f), seq: self.seq });
        TimerHandle(idx.cast())
    }

    /// Once, `ms` milliseconds after `now`; 0 is the next frame.
    pub fn after(&mut self, now: f64, ms: f64, f: impl FnMut(&mut C) + 'static) -> TimerHandle {
        self.start(now, ms, None, Box::new(f))
    }

    /// Every `ms` milliseconds (at least 1) from `now`, until cancelled.
    pub fn every(&mut self, now: f64, ms: f64, f: impl FnMut(&mut C) + 'static) -> TimerHandle {
        let ms = ms.max(1.0);
        self.start(now, ms, Some(ms), Box::new(f))
    }

    pub fn cancel(&mut self, h: TimerHandle) {
        self.arena.remove(h.0.cast());
    }

    /// A one-shot that has not fired, or an `every` not cancelled.
    pub fn active(&self, h: TimerHandle) -> bool {
        self.arena.contains(h.0.cast())
    }

    /// Milliseconds from `now` to the soonest pending timer (0 if one is due); `None`
    /// when none is pending.
    pub fn ms_until_next(&self, now: f64) -> Option<f64> {
        self.arena.iter().map(|(_, e)| (e.due - now).max(0.0)).reduce(f64::min)
    }

    pub fn len(&self) -> usize {
        self.arena.len()
    }

    pub fn is_empty(&self) -> bool {
        self.arena.is_empty()
    }

    /// Drops every pending timer without running it.
    pub fn cancel_all(&mut self) {
        self.arena.clear();
    }
}

/// Starts a one-shot on the context's clock.
pub fn after<C: TimerHost>(cx: &mut C, ms: f64, f: impl FnMut(&mut C) + 'static) -> TimerHandle {
    let now = cx.now_ms();
    cx.timers().after(now, ms, f)
}

/// Starts a repeating timer on the context's clock.
pub fn every<C: TimerHost>(cx: &mut C, ms: f64, f: impl FnMut(&mut C) + 'static) -> TimerHandle {
    let now = cx.now_ms();
    cx.timers().every(now, ms, f)
}

/// Runs what is due at `cx.now_ms()`. Returns how many callbacks ran.
pub fn run_due_timers<C: TimerHost>(cx: &mut C) -> usize {
    let now = cx.now_ms();
    let mut due: Vec<(f64, u64, Idx<Entry<C>>)> = cx
        .timers_ref()
        .arena
        .iter()
        .filter(|(_, e)| e.due <= now && e.f.is_some())
        .map(|(i, e)| (e.due, e.seq, i))
        .collect();
    due.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut ran = 0;
    for (_, _, idx) in due {
        // cancelled by an earlier callback of this round: skip
        let Some(mut f) = cx.timers().arena.get_mut(idx).and_then(|e| e.f.take()) else { continue };
        f(cx);
        ran += 1;
        let timers = cx.timers();
        match timers.arena.get_mut(idx) {
            // cancelled by its own callback: `f` is dropped here
            None => {}
            Some(e) => match e.interval {
                Some(iv) => {
                    e.due = now + iv;
                    e.f = Some(f);
                }
                None => {
                    timers.arena.remove(idx);
                }
            },
        }
    }
    ran
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Cx {
        timers: Timers<Cx>,
        now: f64,
        log: Vec<&'static str>,
    }
    impl TimerHost for Cx {
        fn timers(&mut self) -> &mut Timers<Self> {
            &mut self.timers
        }
        fn timers_ref(&self) -> &Timers<Self> {
            &self.timers
        }
        fn now_ms(&self) -> f64 {
            self.now
        }
    }

    #[test]
    fn after_runs_once_when_due() {
        let mut cx = Cx::default();
        let h = after(&mut cx, 100.0, |cx| cx.log.push("a"));
        assert_eq!(cx.timers.ms_until_next(0.0), Some(100.0));
        cx.now = 99.0;
        assert_eq!(run_due_timers(&mut cx), 0);
        cx.now = 100.0;
        assert_eq!(run_due_timers(&mut cx), 1);
        assert!(!cx.timers.active(h));
        cx.now = 300.0;
        run_due_timers(&mut cx);
        assert_eq!(cx.log, ["a"]);
        assert_eq!(cx.timers.ms_until_next(300.0), None);
    }

    #[test]
    fn every_does_not_replay_missed_intervals() {
        let mut cx = Cx::default();
        every(&mut cx, 10.0, |cx| cx.log.push("t"));
        cx.now = 55.0; // five intervals missed
        run_due_timers(&mut cx);
        assert_eq!(cx.log.len(), 1);
        assert_eq!(cx.timers.ms_until_next(55.0), Some(10.0), "counts again from now");
    }

    #[test]
    fn order_of_falling_due_then_start() {
        let mut cx = Cx::default();
        after(&mut cx, 30.0, |cx| cx.log.push("late"));
        after(&mut cx, 10.0, |cx| cx.log.push("early"));
        after(&mut cx, 10.0, |cx| cx.log.push("early-second"));
        cx.now = 50.0;
        run_due_timers(&mut cx);
        assert_eq!(cx.log, ["early", "early-second", "late"]);
    }

    #[test]
    fn started_while_running_waits_for_next_round() {
        let mut cx = Cx::default();
        after(&mut cx, 0.0, |cx| {
            cx.log.push("first");
            after(cx, 0.0, |cx| cx.log.push("next frame"));
        });
        run_due_timers(&mut cx);
        assert_eq!(cx.log, ["first"]);
        run_due_timers(&mut cx);
        assert_eq!(cx.log, ["first", "next frame"]);
    }

    #[test]
    fn cancel_itself_and_another() {
        let mut cx = Cx::default();
        let other = std::rc::Rc::new(std::cell::Cell::new(TimerHandle::default()));
        let o = other.clone();
        let me = std::rc::Rc::new(std::cell::Cell::new(TimerHandle::default()));
        let m = me.clone();
        me.set(every(&mut cx, 5.0, move |cx| {
            cx.log.push("canceller");
            cx.timers.cancel(o.get());
            cx.timers.cancel(m.get());
        }));
        other.set(after(&mut cx, 5.0, |cx| cx.log.push("never")));
        cx.now = 5.0;
        run_due_timers(&mut cx);
        assert_eq!(cx.log, ["canceller"]);
        assert!(cx.timers.is_empty());
    }
}
