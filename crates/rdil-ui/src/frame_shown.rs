//! Frames on screen (DIL's dil.h, "Frames on screen"). A value an app sets is in the next
//! build of the screen, but that is not yet on screen: a frame thread that stalls runs two
//! key presses in one frame, and the picture the first one asked for is never seen (the
//! press "ignored", the next "moved two").
//!
//! [`Cx::build_serial`] counts the builds of the screen begun; one asked for after a value
//! was set is the first build that can show it. [`Cx::shown_build_serial`] is the newest
//! build whose frame is on screen: what the host presented, or found the window already
//! showing. A fast frame shows the last build's draw list, so it says that build again.
//!
//! The Windows host says so as it presents ([`Cx::note_frame_shown`]), and that it will
//! before its first frame ([`Cx::host_notes_frames_shown`]). A host that does not is taken
//! to have shown a build by the start of the next frame ([`Cx::begin_frame_time`]), which is
//! where its loop is by then.

use crate::cx::Cx;
use rdil_core::frame::FrameTasks;
use std::time::Instant;

#[derive(Debug, Default)]
pub(crate) struct FramesShown {
    /// screens begun so far
    build: u64,
    /// the newest of them on screen
    shown: u64,
    /// the host calls note_frame_shown()
    host_notes: bool,
    /// this frame's begin_frame_time()
    began: Option<Instant>,
    last_ms: f64,
    hooks: FrameTasks<Cx>,
}

impl Cx {
    /// How many builds of the screen have begun.
    pub fn build_serial(&self) -> u64 {
        self.frames_shown.build
    }

    /// The newest build whose frame is on screen.
    pub fn shown_build_serial(&self) -> u64 {
        self.frames_shown.shown
    }

    /// How long the frame last shown took, from its start to its being shown, in ms: what a
    /// "slow frame" log reads. 0 under a host that does not say when it presents.
    pub fn last_frame_ms(&self) -> f64 {
        self.frames_shown.last_ms
    }

    /// `run` is called each time a frame is put on screen, after it; nothing it sets is in a
    /// frame until something asks for one, so a hook with work to do posts it
    /// (`rdil_core::post`). A function or a closure that captures nothing, installed once
    /// however often it is added, at most 16 of them: the rules of a frame task
    /// ([`FrameTasks::add`]). False when it was refused.
    pub fn add_frame_shown_hook<F>(&mut self, run: F) -> bool
    where
        F: Fn(&mut Cx) + Send + Sync + 'static,
    {
        self.frames_shown.hooks.add(run)
    }

    /// For a host: it calls [`Cx::note_frame_shown`] as it presents. Said before the first
    /// frame, or a build not drawn yet (the graphics device still being made) would count as
    /// shown by the start of the next.
    pub fn host_notes_frames_shown(&mut self) {
        self.frames_shown.host_notes = true;
    }

    /// For a host: the frame was put on screen, or the window shows it already.
    pub fn note_frame_shown(&mut self) {
        let took = self.frames_shown.began.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
        self.host_notes_frames_shown();
        self.shown_now(took);
    }

    /// For a host: a frame begins, full or fast, before the frame tasks run (the start of
    /// DIL's `set_frame_time`).
    pub fn begin_frame_time(&mut self) {
        // a host that does not say when it presents: by now the last one's build was put on
        // screen. Said once per build
        if !self.frames_shown.host_notes && self.frames_shown.shown != self.frames_shown.build {
            self.shown_now(0.0);
        }
        self.frames_shown.began = rdil_core::sysclock::instant_now();
    }

    pub(crate) fn count_build(&mut self) {
        self.frames_shown.build += 1;
    }

    fn shown_now(&mut self, took_ms: f64) {
        self.frames_shown.shown = self.frames_shown.build;
        self.frames_shown.last_ms = took_ms;
        FrameTasks::run(self, |cx| &mut cx.frames_shown.hooks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a hook heard: (the build shown, the builds begun).
    #[derive(Default)]
    struct Heard(Vec<(u64, u64)>);

    fn hook(cx: &mut Cx) {
        let now = (cx.shown_build_serial(), cx.build_serial());
        cx.module::<Heard>().0.push(now);
    }

    fn cx() -> Cx {
        let mut cx = Cx::manual();
        assert!(cx.add_frame_shown_hook(hook));
        assert!(cx.add_frame_shown_hook(hook)); // once, however often
        cx
    }

    #[test]
    fn by_the_next_frame_when_the_host_does_not_say() {
        let mut cx = cx();
        cx.begin_frame_time();
        cx.count_build();
        assert_eq!((cx.build_serial(), cx.shown_build_serial()), (1, 0));
        cx.begin_frame_time();
        assert_eq!(cx.shown_build_serial(), 1);
        cx.begin_frame_time(); // a fast frame: no build, nothing new to say
        assert_eq!(cx.module::<Heard>().0, [(1, 1)]);
        assert_eq!(cx.last_frame_ms(), 0.0);
    }

    #[test]
    fn as_the_host_says() {
        let mut cx = cx();
        cx.host_notes_frames_shown();
        for _ in 0..2 {
            cx.begin_frame_time(); // the device is still being made: nothing is drawn
            cx.count_build();
        }
        assert_eq!(cx.shown_build_serial(), 0);
        std::thread::sleep(std::time::Duration::from_millis(2));
        cx.note_frame_shown();
        assert_eq!(cx.shown_build_serial(), 2);
        assert!(cx.last_frame_ms() >= 2.0);
        cx.begin_frame_time();
        cx.note_frame_shown(); // a fast frame shows that build again
        assert_eq!(cx.module::<Heard>().0, [(2, 2), (2, 2)]);
    }
}
