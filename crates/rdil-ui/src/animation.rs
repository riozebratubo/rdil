//! Animation elements (dil_animation.h and its .cpp files): NumberAnimation,
//! ColorAnimation, RotationAnimation, SequentialAnimation, ParallelAnimation,
//! PauseAnimation, PropertyAction and ScriptAction.
//!
//! None of them is an item. rdilc makes each an entry of the tree's animation arena,
//! owned by the component it is written in, and resolves what it moves when it compiles:
//! `target: box; property: "x"` becomes handlers of the component that write and read
//! box.x the way a binding would, dirtying exactly what reads it.
//!
//! The clock is the frame's: the component ticks each animation it holds at the top of
//! every frame with that frame's dt, as it steps an `animate`. Time is kept in
//! milliseconds.
//!
//! A tree of these runs by passes. A pass is one loop of one node: a property animation
//! going from `from` to `to`, a pause waiting, a group running its children. `run` plays
//! passes until `loops` of them are done and hands back the time left over, which is what
//! lets a sequence start its next child part way through a frame rather than at the frame
//! after.
//!
//! Where DIL's animations hold function pointers into generated code, these hold `Fire`
//! tokens (D27): what an animation writes, reads and asks goes to the component through
//! the dispatcher the tick is given (D29), with the floats in `Args::Values`.

use crate::Cx;
use crate::easing::{EasingCurve, ease};
use crate::input::{Args, Dispatch, Fire, fire};
use crate::item::Tree;
use crate::values::{Color, Ctx};
use rdil_core::Idx;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct AnimId(pub(crate) Idx<Animation>);

/// One property an animation moves: what the component is told to write and read it as
/// floats -- one for a number, in dp when it is a length; four for a colour, premultiplied.
///
/// Inside a Behavior, an animation that names no target moves the Behavior's property
/// instead: `target` then says where the change is going, which is `to` when the animation
/// does not say, and `channels` how many floats the property is -- two for a width, which
/// moves its offset and its fraction together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimProp {
    pub write: Fire,
    pub read: Fire,
    pub target: Option<Fire>,
    /// 0: the animation's own width
    pub channels: i32,
    /// a fast animation's write in a fast frame
    pub fast_write: Option<Fire>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RotationDirection {
    #[default]
    Numerical,
    Clockwise,
    Counterclockwise,
    Shortest,
}

/// Which property animation it is: what `from` and `to` are.
#[derive(Clone, Debug, PartialEq)]
pub enum PropHow {
    Number { from: f32, to: f32, has_from: bool, has_to: bool },
    Color { from: Color, to: Color, has_from: bool, has_to: bool },
    /// A NumberAnimation that knows it is turning: `direction` decides which way round.
    Rotation { from: f32, to: f32, has_from: bool, has_to: bool, direction: RotationDirection },
    Spring(crate::spring::Spring),
    Smoothed(crate::spring::Smoothed),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropertyAnimation {
    /// default duration is 250
    pub ms: f32,
    pub easing: EasingCurve,
    pub how: PropHow,
    pub(crate) props: Vec<AnimProp>,
    /// where each property's floats start in the arrays
    pub(crate) at: Vec<usize>,
    // every property's floats, one after another
    pub(crate) from: Vec<f32>,
    pub(crate) to: Vec<f32>,
    pub(crate) end: Vec<f32>,
    elapsed: f32,
}

impl PropertyAnimation {
    /// (Out of line, as Animation::new is: generated code makes one at each animation.)
    #[inline(never)]
    pub fn new(how: PropHow) -> PropertyAnimation {
        PropertyAnimation { ms: 250.0, easing: EasingCurve::default(), how, props: Vec::new(), at: Vec::new(), from: Vec::new(), to: Vec::new(), end: Vec::new(), elapsed: 0.0 }
    }
    pub fn number() -> PropertyAnimation {
        PropertyAnimation::new(PropHow::Number { from: 0.0, to: 0.0, has_from: false, has_to: false })
    }
    pub fn color() -> PropertyAnimation {
        PropertyAnimation::new(PropHow::Color { from: Color::default(), to: Color::default(), has_from: false, has_to: false })
    }
    pub fn spring() -> PropertyAnimation {
        PropertyAnimation::new(PropHow::Spring(crate::spring::Spring::default()))
    }
    pub fn smoothed() -> PropertyAnimation {
        PropertyAnimation::new(PropHow::Smoothed(crate::spring::Smoothed::default()))
    }
    pub fn rotation() -> PropertyAnimation {
        PropertyAnimation::new(PropHow::Rotation { from: 0.0, to: 0.0, has_from: false, has_to: false, direction: RotationDirection::Numerical })
    }

    // ---- its fields, as generated code writes them ----

    /// `from` of a number, a rotation, a spring or a smoothed move.
    pub fn from_mut(&mut self) -> &mut f32 {
        match &mut self.how {
            PropHow::Number { from, .. } | PropHow::Rotation { from, .. } => from,
            PropHow::Spring(s) => &mut s.from,
            PropHow::Smoothed(s) => &mut s.from,
            PropHow::Color { .. } => panic!("a ColorAnimation's from is a colour"),
        }
    }
    pub fn to_mut(&mut self) -> &mut f32 {
        match &mut self.how {
            PropHow::Number { to, .. } | PropHow::Rotation { to, .. } => to,
            PropHow::Spring(s) => &mut s.to,
            PropHow::Smoothed(s) => &mut s.to,
            PropHow::Color { .. } => panic!("a ColorAnimation's to is a colour"),
        }
    }
    pub fn from_color_mut(&mut self) -> &mut Color {
        match &mut self.how {
            PropHow::Color { from, .. } => from,
            _ => panic!("not a ColorAnimation"),
        }
    }
    pub fn to_color_mut(&mut self) -> &mut Color {
        match &mut self.how {
            PropHow::Color { to, .. } => to,
            _ => panic!("not a ColorAnimation"),
        }
    }
    /// `from` and `to` were written in the .dil: otherwise a pass starts where the
    /// property is.
    pub fn set_has(&mut self, from: bool, to: bool) {
        match &mut self.how {
            PropHow::Number { has_from, has_to, .. } | PropHow::Rotation { has_from, has_to, .. } | PropHow::Color { has_from, has_to, .. } => (*has_from, *has_to) = (from, to),
            PropHow::Spring(s) => (s.has_from, s.has_to) = (from, to),
            PropHow::Smoothed(s) => (s.has_from, s.has_to) = (from, to),
        }
    }
    pub fn direction_mut(&mut self) -> &mut RotationDirection {
        match &mut self.how {
            PropHow::Rotation { direction, .. } => direction,
            _ => panic!("not a RotationAnimation"),
        }
    }
    pub fn spring_mut(&mut self) -> &mut crate::spring::Spring {
        match &mut self.how {
            PropHow::Spring(s) => s,
            _ => panic!("not a SpringAnimation"),
        }
    }
    pub fn smoothed_mut(&mut self) -> &mut crate::spring::Smoothed {
        match &mut self.how {
            PropHow::Smoothed(s) => s,
            _ => panic!("not a SmoothedAnimation"),
        }
    }

    /// What it moves. Called once, as the component that holds it is made.
    pub fn set_props(&mut self, props: &[AnimProp]) {
        self.props = props.to_vec();
        self.at.clear();
        let mut n = 0usize;
        for i in 0..props.len() {
            self.at.push(n);
            n += self.chan(i);
        }
        self.from = vec![0.0; n];
        self.to = vec![0.0; n];
        self.end = vec![0.0; n];
    }

    /// how many floats `from` and `to` hold
    fn width(&self) -> usize {
        match self.how {
            PropHow::Color { .. } => 4,
            _ => 1,
        }
    }
    /// (the floats, whether `from` was written)
    #[allow(clippy::wrong_self_convention)] // DIL's name: the value of `from`, not a conversion
    fn from_value(&self) -> ([f32; 4], bool) {
        match &self.how {
            PropHow::Number { from, has_from, .. } | PropHow::Rotation { from, has_from, .. } => ([*from, 0.0, 0.0, 0.0], *has_from),
            PropHow::Spring(s) => ([s.from, 0.0, 0.0, 0.0], s.has_from),
            PropHow::Smoothed(s) => ([s.from, 0.0, 0.0, 0.0], s.has_from),
            PropHow::Color { from, has_from, .. } => (crate::anim::premul_split(*from), *has_from),
        }
    }
    fn to_value(&self) -> ([f32; 4], bool) {
        match &self.how {
            PropHow::Number { to, has_to, .. } | PropHow::Rotation { to, has_to, .. } => ([*to, 0.0, 0.0, 0.0], *has_to),
            PropHow::Spring(s) => ([s.to, 0.0, 0.0, 0.0], s.has_to),
            PropHow::Smoothed(s) => ([s.to, 0.0, 0.0, 0.0], s.has_to),
            PropHow::Color { to, has_to, .. } => (crate::anim::premul_split(*to), *has_to),
        }
    }
    /// RotationAnimation picks its way round. Each case is the obvious loop ("add full
    /// turns until the difference has the right sign") in closed form. A positive multiple
    /// of 360 is deliberately kept: `to: 720` clockwise means two whole turns.
    fn aim(&self, start: f32, end: &mut f32) {
        let PropHow::Rotation { direction, .. } = self.how else { return };
        let diff = *end - start;
        match direction {
            RotationDirection::Clockwise if diff < 0.0 => *end += 360.0 * (-diff / 360.0).ceil(),
            RotationDirection::Counterclockwise if diff > 0.0 => *end -= 360.0 * (diff / 360.0).ceil(),
            RotationDirection::Shortest if diff > 180.0 => *end -= 360.0 * ((diff - 180.0) / 360.0).ceil(),
            RotationDirection::Shortest if diff < -180.0 => *end += 360.0 * ((-diff - 180.0) / 360.0).ceil(),
            _ => {}
        }
    }
    /// Property `i`: how many floats it is.
    fn chan(&self, i: usize) -> usize {
        match self.props[i].channels {
            0 => self.width(),
            n => n.clamp(1, 4) as usize,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AnimWhat {
    /// Its children one after another. Played backwards, last to first.
    Sequential { kids: Vec<AnimId>, at: usize },
    /// Its children at once; a pass ends when the last of them does. Transition is
    /// one, run when a state change picks it.
    Parallel { kids: Vec<AnimId>, done: Vec<bool> },
    Pause { ms: f32, elapsed: f32 },
    /// Takes no time: tells the component once per pass. PropertyAction's sets its
    /// property; ScriptAction's is the statements written in `script`.
    Action { fire: Option<Fire>, done: bool },
    Property(PropertyAnimation),
    Anchor(AnchorAnimation),
}

/// AnchorAnimation, in a Transition (dil_anim_anchor.cpp): the items an
/// AnchorChanges moves go from where they were to where their anchors now put them, along
/// `easing`, placed by their container in the layout pass -- so what follows one of them
/// follows it on the way.
///
/// It moves nothing itself. It hands each item an AnchorMotion -- where the item was when
/// the state changed, and how far along it is -- and the container holding the item blends
/// that with where the item's anchors put it, as it places it.
#[derive(Clone, Debug, PartialEq)]
pub struct AnchorAnimation {
    pub ms: f32,
    pub easing: EasingCurve,
    items: Vec<crate::item::ItemId>,
    elapsed: f32,
    primed: bool,
    live: bool,
    layout: bool,
}

impl Default for AnchorAnimation {
    fn default() -> AnchorAnimation {
        AnchorAnimation { ms: 250.0, easing: EasingCurve::default(), items: Vec::new(), elapsed: 0.0, primed: false, live: false, layout: false }
    }
}

impl AnchorAnimation {
    /// The anchored items it moves. Called once, as the component is made.
    pub fn set_items(&mut self, items: &[crate::item::ItemId]) {
        self.items = items.to_vec();
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParentAnimation {
    pub via: Option<crate::item::ItemId>,
    /// the items it takes through `via`
    pub items: Vec<crate::item::ItemId>,
    /// its transition is starting or running
    armed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    // ---- what a .dil writes ----
    /// Animation.Infinite is -2; any negative repeats forever
    pub loops: i32,
    /// stop() lets the loop that is running finish
    pub always_run_to_end: bool,
    // started, stopped and finished. `finished` is only when it ran to its end by
    // itself, never when stopped.
    pub on_started: Option<Fire>,
    pub on_stopped: Option<Fire>,
    pub on_finished: Option<Fire>,
    /// Which way the next start runs: a reversed transition plays backwards.
    pub start_backward: bool,
    /// what holds it, when something does
    pub group: Option<AnimId>,
    /// a Transition's two
    pub enabled: bool,
    pub reversible: bool,
    /// ParentAnimation (dil_anim_parent.cpp): a ParallelAnimation that also holds
    /// the items a ParentChange moves in `via` until its animations are done -- painted
    /// there, above whatever `via` is above -- before they go where the state puts them.
    pub parent: Option<ParentAnimation>,
    pub what: AnimWhat,
    // ---- fast frames (fast.rs) ----
    // It does nothing but turn (1), fade (2) or scale (4) these items -- `fields` is those
    // bits together. While it is the only thing running, the frames it asks for are drawn
    // by fast::fast_frame(), which steps it and rewrites only what those items drew.
    fast: bool,
    fast_items: Vec<crate::item::ItemId>,
    fast_fields: u8,
    fast_native: bool,
    loop_: i32,
    begun: bool,
    backward: bool,
    running: bool,
    paused: bool,
    /// asked to start, not yet begun
    fresh: bool,
    /// begun: `started` has been said
    live: bool,
    /// stop() with alwaysRunToEnd: end with this loop
    stopping: bool,
    /// complete(): to the end at the next frame
    completing: bool,
    /// stopped between frames: say so at the next one
    say_stop: bool,
}

impl Animation {
    /// (Out of line: a large struct written field by field at each of the controls' many
    /// animations was over a kilobyte of code in a blank app; the size work after R12.)
    #[inline(never)]
    pub fn new(what: AnimWhat) -> Animation {
        Animation {
            loops: 1,
            always_run_to_end: false,
            on_started: None,
            on_stopped: None,
            on_finished: None,
            start_backward: false,
            group: None,
            enabled: true,
            reversible: false,
            parent: None,
            what,
            fast: false,
            fast_items: Vec::new(),
            fast_fields: 0,
            fast_native: false,
            loop_: 0,
            begun: false,
            backward: false,
            running: false,
            paused: false,
            fresh: false,
            live: false,
            stopping: false,
            completing: false,
            say_stop: false,
        }
    }
    pub fn sequential() -> Animation {
        Animation::new(AnimWhat::Sequential { kids: Vec::new(), at: 0 })
    }
    pub fn parallel() -> Animation {
        Animation::new(AnimWhat::Parallel { kids: Vec::new(), done: Vec::new() })
    }
    /// default duration is 250.
    pub fn pause(ms: f32) -> Animation {
        Animation::new(AnimWhat::Pause { ms, elapsed: 0.0 })
    }
    pub fn action(fire: Option<Fire>) -> Animation {
        Animation::new(AnimWhat::Action { fire, done: false })
    }
    #[inline(never)]
    pub fn property(p: PropertyAnimation) -> Animation {
        Animation::new(AnimWhat::Property(p))
    }
    pub fn anchor() -> Animation {
        Animation::new(AnimWhat::Anchor(AnchorAnimation::default()))
    }
    pub fn parent_animation() -> Animation {
        Animation { parent: Some(ParentAnimation::default()), ..Animation::parallel() }
    }
    /// A PauseAnimation's duration.
    pub fn pause_ms_mut(&mut self) -> &mut f32 {
        match &mut self.what {
            AnimWhat::Pause { ms, .. } => ms,
            _ => panic!("not a PauseAnimation"),
        }
    }
    /// What a PropertyAction or a ScriptAction tells its component.
    pub fn action_mut(&mut self) -> &mut Option<Fire> {
        match &mut self.what {
            AnimWhat::Action { fire, .. } => fire,
            _ => panic!("not an action"),
        }
    }
    pub fn running(&self) -> bool {
        self.running
    }
    pub fn paused(&self) -> bool {
        self.running && self.paused
    }
    /// Whether the next frame has anything to do for it.
    pub fn wants_frames(&self) -> bool {
        self.running && !self.paused
    }
    fn kids(&self) -> &[AnimId] {
        match &self.what {
            AnimWhat::Sequential { kids, .. } | AnimWhat::Parallel { kids, .. } => kids,
            _ => &[],
        }
    }
}

impl Tree {
    pub fn create_animation(&mut self, a: Animation) -> AnimId {
        AnimId(self.anims.insert(a))
    }

    pub fn destroy_animation(&mut self, id: AnimId) {
        // gone mid-run, it leaves no trip behind naming items that went with it
        self.transit_forget(id.0.to_bits());
        self.fast_unregister(id);
        self.anims.remove(id.0);
    }

    /// Makes it a fast animation: it does nothing but turn (1), fade (2) or scale (4)
    /// `items`. Called once, as the component that holds it is made.
    pub fn anim_set_fast(&mut self, id: AnimId, items: &[crate::item::ItemId], fields: u8) {
        let Some(a) = self.anims.get_mut(id.0) else { return };
        (a.fast_items, a.fast_fields, a.fast) = (items.to_vec(), fields, true);
        self.fast_register(id);
    }

    /// A native one (StackView's slide, nav.rs): what it moves is decided as it runs.
    /// [`crate::nav::stack_fast_refresh`] names its items at the top of each full frame
    /// (none: no fast frames now) and [`crate::nav::stack_fast_apply`] moves them after
    /// each fast-frame step. Field 8 is a translation: the targets' x and y, written
    /// without a layout pass.
    pub fn anim_set_fast_native(&mut self, id: AnimId, fields: u8) {
        let Some(a) = self.anims.get_mut(id.0) else { return };
        (a.fast_fields, a.fast, a.fast_native) = (fields, true, true);
        a.fast_items.clear();
        self.fast_register(id);
    }

    pub(crate) fn anim_fast_native(&self, id: AnimId) -> bool {
        self.anims.get(id.0).is_some_and(|a| a.fast_native)
    }

    /// What a native fast animation moves now.
    pub(crate) fn anim_fast_native_items(&mut self, id: AnimId, items: &[crate::item::ItemId]) {
        if let Some(a) = self.anims.get_mut(id.0).filter(|a| a.fast_native) {
            a.fast_items.clear();
            a.fast_items.extend_from_slice(items);
        }
    }

    pub(crate) fn anim_fast_items(&self, id: AnimId) -> (Vec<crate::item::ItemId>, u8) {
        self.anims.get(id.0).map_or((Vec::new(), 0), |a| (a.fast_items.clone(), a.fast_fields))
    }

    /// Whether a fast frame may step it by `ms`: it has nothing to say (started, stopped,
    /// finished) on the way, which is the component's to say.
    pub(crate) fn anim_fast_steppable(&self, id: AnimId, ms: f32) -> bool {
        let Some(a) = self.anims.get(id.0) else { return true };
        if !a.running || a.paused {
            return true; // a fast frame does nothing to it
        }
        if a.fresh || a.say_stop || a.completing || a.stopping || !a.live || a.group.is_some() {
            return false;
        }
        if a.loops < 0 {
            return true;
        }
        // A step that reaches the end finishes it, and `finished` is the component's to say.
        let rest = self.anim_fast_rest_ms(id);
        rest >= 0.0 && ms < rest
    }

    /// The time left in this pass and the loops after it, in ms; negative when it has no
    /// end known ahead.
    pub(crate) fn anim_fast_rest_ms(&self, id: AnimId) -> f32 {
        let Some(a) = self.anims.get(id.0) else { return -1.0 };
        if a.loops < 0 {
            return -1.0;
        }
        let d = self.anim_duration(id);
        // how far into the pass running it is; only a property animation knows
        let pass = match &a.what {
            AnimWhat::Property(p) => p.elapsed,
            _ => -1.0,
        };
        let elapsed = if a.begun { pass } else { 0.0 };
        if d <= 0.0 || elapsed < 0.0 {
            return -1.0;
        }
        (d - elapsed) + d * (a.loops - a.loop_ - 1) as f32
    }

    pub fn animation(&self, id: AnimId) -> Option<&Animation> {
        self.anims.get(id.0)
    }

    pub fn animation_mut(&mut self, id: AnimId) -> Option<&mut Animation> {
        self.anims.get_mut(id.0)
    }

    /// Puts `kid` in the group `group`, after what it holds.
    pub fn anim_add(&mut self, group: AnimId, kid: AnimId) {
        if let Some(k) = self.anims.get_mut(kid.0) {
            k.group = Some(group);
        }
        if let Some(AnimWhat::Sequential { kids, .. } | AnimWhat::Parallel { kids, .. }) = self.anims.get_mut(group.0).map(|g| &mut g.what) {
            kids.push(kid);
        }
    }

    /// How long one pass takes, in ms; negative when that is not known ahead.
    pub fn anim_duration(&self, id: AnimId) -> f32 {
        let Some(a) = self.anims.get(id.0) else { return 0.0 };
        match &a.what {
            AnimWhat::Sequential { kids, .. } => {
                let mut sum = 0.0f32;
                for &k in kids {
                    let t = self.anim_total(k);
                    if t < 0.0 {
                        return -1.0;
                    }
                    sum += t;
                }
                sum
            }
            AnimWhat::Parallel { kids, .. } => {
                let mut most = 0.0f32;
                for &k in kids {
                    let t = self.anim_total(k);
                    if t < 0.0 {
                        return -1.0;
                    }
                    if t > most {
                        most = t;
                    }
                }
                most
            }
            AnimWhat::Pause { ms, .. } => *ms,
            AnimWhat::Action { .. } => 0.0,
            // a spring's and a smoothed move's length is not known ahead
            AnimWhat::Property(p) if matches!(p.how, PropHow::Spring(_) | PropHow::Smoothed(_)) => -1.0,
            AnimWhat::Property(p) => p.ms,
            AnimWhat::Anchor(a) => a.ms,
        }
    }

    /// ...and how long all of its loops take.
    pub fn anim_total(&self, id: AnimId) -> f32 {
        let d = self.anim_duration(id);
        let loops = self.anims.get(id.0).map_or(1, |a| a.loops);
        if d < 0.0 || loops < 0 {
            return -1.0;
        }
        d * loops as f32
    }

    /// From the start, in the direction given: the next run begins a pass.
    pub(crate) fn anim_rewind(&mut self, id: AnimId, backward: bool) {
        if let Some(a) = self.anims.get_mut(id.0) {
            (a.loop_, a.begun, a.backward) = (0, false, backward);
        }
    }

    // ---- the methods, from handlers ----
    //
    // start() asks; the animation begins at the next frame, which is when `from` is taken,
    // `started` is said and time starts to count -- so one started while the component is
    // being built waits for its bindings, and one started by a tap moves in the frame
    // after the tap, by that frame's dt.

    pub fn anim_start(&mut self, id: AnimId) {
        let Some(a) = self.anims.get_mut(id.0) else { return };
        if a.running && !a.stopping {
            return; // starting a running animation does nothing
        }
        (a.running, a.paused, a.stopping) = (true, false, false);
        if !a.live {
            a.fresh = true;
        }
        self.want_next_frame(); // it begins in the next one
    }

    pub fn anim_stop(&mut self, id: AnimId) {
        let Some(a) = self.anims.get_mut(id.0) else { return };
        if !a.running {
            return;
        }
        if a.always_run_to_end && a.live && !a.paused {
            a.stopping = true; // the loop that is running ends it
            return;
        }
        (a.running, a.paused, a.fresh, a.completing, a.stopping) = (false, false, false, false, false);
        if a.live {
            a.say_stop = true; // `started` was said, so `stopped` is owed
        }
        a.live = false;
        self.anim_halted(id);
    }

    pub fn anim_restart(&mut self, id: AnimId) {
        let Some(a) = self.anims.get_mut(id.0) else { return };
        let was = a.running;
        if was {
            (a.running, a.paused) = (false, false);
            if a.live {
                a.say_stop = true;
            }
            a.live = false;
        }
        (a.stopping, a.completing) = (false, false);
        if was {
            self.anim_halted(id);
        }
        self.anim_start(id);
    }

    pub fn anim_pause(&mut self, id: AnimId) {
        if let Some(a) = self.anims.get_mut(id.0)
            && a.running
        {
            a.paused = true;
        }
    }

    pub fn anim_resume(&mut self, id: AnimId) {
        let Some(a) = self.anims.get_mut(id.0) else { return };
        a.paused = false;
        if a.running {
            self.want_next_frame();
        }
    }

    pub fn anim_complete(&mut self, id: AnimId) {
        let Some(a) = self.anims.get_mut(id.0) else { return };
        if a.running {
            a.completing = true;
            self.want_next_frame();
        }
    }

    /// `running` and `paused`, which a binding or a handler writes and a binding reads
    /// back, polled.
    pub fn anim_running(&self, id: AnimId) -> bool {
        self.anims.get(id.0).is_some_and(|a| a.running())
    }
    pub fn anim_paused(&self, id: AnimId) -> bool {
        self.anims.get(id.0).is_some_and(|a| a.paused())
    }
    pub fn anim_set_running(&mut self, id: AnimId, on: bool) {
        if on { self.anim_start(id) } else { self.anim_stop(id) }
    }
    pub fn anim_set_paused(&mut self, id: AnimId, on: bool) {
        if on { self.anim_pause(id) } else { self.anim_resume(id) }
    }

    /// A Transition, run: `backward` when a reversible one plays the other way.
    pub fn transition_run(&mut self, id: AnimId, backward: bool) {
        if let Some(a) = self.anims.get_mut(id.0) {
            a.start_backward = backward;
        }
        self.anim_restart(id);
        self.anim_prime(id);
    }

    /// A transition is about to run: take hold of what has to be held from the frame the
    /// state changes in, before it first ticks. (Only the kinds that hold something do
    /// anything: none yet.)
    pub(crate) fn anim_prime(&mut self, id: AnimId) {
        if matches!(self.anims.get(id.0).map(|a| &a.what), Some(AnimWhat::Anchor(_))) {
            self.anchor_prime(id);
        }
        let kids = self.anims.get(id.0).map(|a| a.kids().to_vec()).unwrap_or_default();
        for k in kids {
            self.anim_prime(k);
        }
        if let Some(p) = self.anims.get_mut(id.0).and_then(|a| a.parent.as_mut()) {
            p.armed = true;
        }
    }

    /// A ParentChange is moving `it` to `home`, at `at`: true when the ParentAnimation
    /// `id` took it through its `via` instead, which it does while its transition is
    /// starting or running.
    pub fn parent_anim_route(&mut self, id: AnimId, it: crate::item::ItemId, home: crate::item::ItemId, at: i32) -> bool {
        let Some(p) = self.anims.get(id.0).and_then(|a| a.parent.as_ref()) else { return false };
        let Some(via) = p.via.filter(|&via| p.armed && via != home && p.items.contains(&it)) else { return false };
        self.transit_begin(it, via, home, at, id.0.to_bits());
        true
    }

    /// The items a ParentAnimation held go where the state puts them.
    fn parent_anim_land(&mut self, id: AnimId) {
        let Some(p) = self.anims.get_mut(id.0).and_then(|a| a.parent.as_mut()) else { return };
        p.armed = false;
        self.transit_end(id.0.to_bits());
    }

    fn anchor(&mut self, id: AnimId) -> Option<&mut AnchorAnimation> {
        match &mut self.anims.get_mut(id.0)?.what {
            AnimWhat::Anchor(a) => Some(a),
            _ => None,
        }
    }

    /// The frame the state changes in, before the new anchors are laid out: where each
    /// item is now, held there until the animation first ticks.
    fn anchor_prime(&mut self, id: AnimId) {
        let Some(items) = self.anchor(id).map(|a| a.items.clone()) else { return };
        for it in items {
            let Some(parent) = self.get(it).filter(|n| n.anchors.is_some()).and_then(|n| n.parent) else { continue };
            // every parent an AnchorChanges can use places children by x and y
            let (o, f) = (self.child_origin(parent), self.frame(it));
            if let Some(an) = self.get_mut(it).and_then(|n| n.anchors.as_deref_mut()) {
                an.motion = Some(crate::item::AnchorMotion { from: crate::values::Rect { x: f.x - o.x, y: f.y - o.y, w: f.w, h: f.h }, k: 0.0, live: true });
            }
            self.relayout(it);
        }
        if let Some(a) = self.anchor(id) {
            (a.primed, a.live, a.layout, a.elapsed) = (true, true, true, 0.0);
        }
    }

    fn anchor_put(&mut self, id: AnimId, k: f32) {
        let Some(items) = self.anchor(id).map(|a| a.items.clone()) else { return };
        for it in items {
            let Some(n) = self.get_mut(it) else { continue };
            let parent = n.parent;
            let Some(m) = n.anchors.as_deref_mut().and_then(|an| an.motion.as_mut()) else { continue };
            m.k = k;
            if m.live
                && let Some(p) = parent
            {
                self.rearrange(p); // it places the item, from here to its anchors
            }
        }
    }

    /// The items go back to their anchors alone; the component lays them out once more to
    /// put them there.
    fn anchor_release(&mut self, id: AnimId) {
        let Some(items) = self.anchor(id).map(|a| a.items.clone()) else { return };
        for it in items {
            if let Some(an) = self.get_mut(it).and_then(|n| n.anchors.as_deref_mut()) {
                an.motion = None;
            }
            self.relayout(it);
        }
        if let Some(a) = self.anchor(id) {
            (a.live, a.layout) = (false, true);
        }
    }

    /// Whether the next frame needs a layout for an AnchorAnimation: while it moves, and
    /// once more after it ends, to put the items where their anchors say.
    pub fn anim_take_layout(&mut self, id: AnimId) -> bool {
        match self.anchor(id) {
            Some(a) => {
                let r = a.layout;
                a.layout = a.live;
                r
            }
            None => false,
        }
    }

    /// ...and the other end: it was stopped, or started again, while it ran -- let go.
    pub(crate) fn anim_halted(&mut self, id: AnimId) {
        if self.anchor(id).is_some_and(|a| a.live) {
            self.anchor_release(id);
        }
        let kids = self.anims.get(id.0).map(|a| a.kids().to_vec()).unwrap_or_default();
        for k in kids {
            self.anim_halted(k);
        }
        self.parent_anim_land(id);
    }
}

/// Tells the component, and hands back what it answered.
fn ask(cx: &mut Cx, d: Dispatch<'_>, f: Fire, v: [f32; 4]) -> ([f32; 4], bool) {
    let mut args = Args::Values { v, ok: false };
    d(cx, f, &mut args);
    match args {
        Args::Values { v, ok } => (v, ok),
        _ => (v, false),
    }
}

fn write(cx: &mut Cx, d: Dispatch<'_>, p: &AnimProp, v: [f32; 4]) {
    // in a fast frame, through its fast writer, which moves only what is drawn
    let f = match p.fast_write {
        Some(f) if cx.tree.in_fast_frame() => f,
        _ => p.write,
    };
    fire(cx, d, Some(f), Args::Values { v, ok: true });
}

fn prop(cx: &mut Cx, id: AnimId) -> Option<&mut PropertyAnimation> {
    match &mut cx.tree.anims.get_mut(id.0)?.what {
        AnimWhat::Property(p) => Some(p),
        _ => None,
    }
}

/// A pass starts: take what it needs.
fn begin(cx: &mut Cx, d: Dispatch<'_>, id: AnimId, backward: bool) {
    let Some(a) = cx.tree.anims.get_mut(id.0) else { return };
    match &mut a.what {
        AnimWhat::Sequential { kids, at } => {
            *at = 0;
            let first = if backward { kids.last().copied() } else { kids.first().copied() };
            if let Some(k) = first {
                cx.tree.anim_rewind(k, backward);
            }
        }
        AnimWhat::Parallel { kids, done } => {
            *done = vec![false; kids.len()];
            let kids = kids.clone();
            for k in kids {
                cx.tree.anim_rewind(k, backward);
            }
        }
        AnimWhat::Pause { elapsed, .. } => *elapsed = 0.0,
        AnimWhat::Action { done, .. } => *done = false,
        AnimWhat::Anchor(a) => {
            if !a.primed {
                cx.tree.anchor_prime(id); // started some other way than by a state change
            }
            if let Some(a) = cx.tree.anchor(id) {
                (a.primed, a.elapsed) = (false, 0.0);
            }
        }
        AnimWhat::Property(p) => match p.how {
            PropHow::Spring(_) => crate::spring::spring_begin(cx, d, id),
            PropHow::Smoothed(_) => crate::spring::smoothed_begin(cx, d, id),
            _ => property_begin(cx, d, id),
        },
    }
}

/// Every property written from where the pass has it now (`from`), or from where it ends
/// (`to`): what a spring and a smoothed move write each step.
pub(crate) fn property_write_from(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    property_write(cx, d, id, false);
}

pub(crate) fn property_write_to(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    property_write(cx, d, id, true);
}

fn property_write(cx: &mut Cx, d: Dispatch<'_>, id: AnimId, end: bool) {
    let count = prop(cx, id).map_or(0, |p| p.props.len());
    for i in 0..count {
        let Some(p) = prop(cx, id) else { return };
        let (at, pr) = (p.at[i], p.props[i]);
        let mut v = [0.0f32; 4];
        for c in 0..p.chan(i) {
            v[c] = if end { p.to[at + c] } else { p.from[at + c] };
        }
        write(cx, d, &pr, v);
    }
}

pub(crate) fn property_begin(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    let Some(p) = prop(cx, id) else { return };
    let (own, count) = (p.width(), p.props.len());
    for i in 0..count {
        let Some(p) = prop(cx, id) else { return };
        let (w, at, pr) = (p.chan(i), p.at[i], p.props[i]);
        let ((given_from, has_from), (given_to, has_to)) = (p.from_value(), p.to_value());
        // Unwritten, `from` is wherever the property is as the pass starts. `to` unwritten
        // is where a Behavior's change is going, and otherwise where the property is too.
        // What is written fills the animation's own floats; a width's second one, its
        // fraction, goes to 0.
        let (here, _) = ask(cx, d, pr.read, [0.0; 4]);
        let (aim_at, has_aim) = match pr.target.filter(|_| !has_to) {
            Some(t) => ask(cx, d, t, [0.0; 4]),
            None => ([0.0; 4], false),
        };
        let Some(p) = prop(cx, id) else { return };
        for k in 0..w {
            p.from[at + k] = if has_from {
                if k < own { given_from[k] } else { 0.0 }
            } else {
                here[k]
            };
            let t = if has_to {
                if k < own { given_to[k] } else { 0.0 }
            } else if has_aim {
                aim_at[k]
            } else {
                here[k]
            };
            (p.to[at + k], p.end[at + k]) = (t, t);
        }
        let (start, mut end) = (p.from[at], p.to[at]);
        p.aim(start, &mut end);
        p.to[at] = end;
    }
    if let Some(p) = prop(cx, id) {
        p.elapsed = 0.0;
    }
}

fn property_put(cx: &mut Cx, d: Dispatch<'_>, id: AnimId, k: f32) {
    let count = prop(cx, id).map_or(0, |p| p.props.len());
    for i in 0..count {
        let Some(p) = prop(cx, id) else { return };
        let (at, pr) = (p.at[i], p.props[i]);
        let mut v = [0.0f32; 4];
        for c in 0..p.chan(i) {
            let (f, t) = (p.from[at + c], p.to[at + c]);
            v[c] = f + (t - f) * k;
        }
        write(cx, d, &pr, v);
    }
}

/// Exactly the end, not wherever the curve's arithmetic leaves it.
fn property_finish(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    let count = prop(cx, id).map_or(0, |p| p.props.len());
    for i in 0..count {
        let Some(p) = prop(cx, id) else { return };
        let (at, pr) = (p.at[i], p.props[i]);
        let mut v = [0.0f32; 4];
        let n = p.chan(i);
        v[..n].copy_from_slice(&p.end[at..at + n]);
        write(cx, d, &pr, v);
    }
}

fn kid(cx: &Cx, id: AnimId, i: usize) -> Option<AnimId> {
    let a = cx.tree.anims.get(id.0)?;
    let kids = a.kids();
    let at = if a.backward && matches!(a.what, AnimWhat::Sequential { .. }) { kids.len().checked_sub(1 + i)? } else { i };
    kids.get(at).copied()
}

/// Left over once the pass ends, else negative.
fn advance(cx: &mut Cx, d: Dispatch<'_>, id: AnimId, mut ms: f32) -> f32 {
    let Some(a) = cx.tree.anims.get_mut(id.0) else { return ms };
    let backward = a.backward;
    match &mut a.what {
        AnimWhat::Sequential { kids, at } => {
            let n = kids.len();
            let mut i = *at;
            while i < n {
                let Some(k) = kid(cx, id, i) else { break };
                let left = run(cx, d, k, ms);
                if left < 0.0 {
                    return -1.0;
                }
                ms = left;
                i += 1;
                if let Some(AnimWhat::Sequential { at, .. }) = cx.tree.anims.get_mut(id.0).map(|a| &mut a.what) {
                    *at = i;
                }
                if i < n
                    && let Some(next) = kid(cx, id, i)
                {
                    cx.tree.anim_rewind(next, backward);
                }
            }
            ms
        }
        AnimWhat::Parallel { kids, .. } => {
            // The pass ends with its last child, and what that child left over is what the
            // pass leaves: the least left over of those ending now.
            let kids = kids.clone();
            let (mut least, mut all) = (ms, true);
            for (i, k) in kids.into_iter().enumerate() {
                let done = matches!(cx.tree.anims.get(id.0).map(|a| &a.what), Some(AnimWhat::Parallel { done, .. }) if done.get(i).copied().unwrap_or(true));
                if done {
                    continue;
                }
                let left = run(cx, d, k, ms);
                if left < 0.0 {
                    all = false;
                    continue;
                }
                if let Some(AnimWhat::Parallel { done, .. }) = cx.tree.anims.get_mut(id.0).map(|a| &mut a.what)
                    && let Some(x) = done.get_mut(i)
                {
                    *x = true;
                }
                if left < least {
                    least = left;
                }
            }
            let left = if all { least } else { -1.0 };
            if left >= 0.0 {
                cx.tree.parent_anim_land(id);
            }
            left
        }
        AnimWhat::Pause { ms: length, elapsed } => {
            *elapsed += ms;
            if *elapsed >= *length { *elapsed - *length } else { -1.0 }
        }
        AnimWhat::Action { fire: f, done } => {
            if !*done {
                *done = true;
                let f = *f;
                fire(cx, d, f, Args::None);
            }
            ms
        }
        AnimWhat::Anchor(a) => {
            a.elapsed += ms;
            let (length, elapsed, easing) = (a.ms, a.elapsed, a.easing);
            if length <= 0.0 || elapsed >= length {
                cx.tree.anchor_put(id, 1.0);
                cx.tree.anchor_release(id);
                return if length <= 0.0 { elapsed } else { elapsed - length };
            }
            let at = elapsed / length;
            cx.tree.anchor_put(id, if backward { 1.0 - ease(&easing, 1.0 - at) } else { ease(&easing, at) });
            -1.0
        }
        AnimWhat::Property(p) if matches!(p.how, PropHow::Spring(_)) => crate::spring::spring_advance(cx, d, id, ms),
        AnimWhat::Property(p) if matches!(p.how, PropHow::Smoothed(_)) => crate::spring::smoothed_advance(cx, d, id, ms),
        AnimWhat::Property(p) => {
            p.elapsed += ms;
            let (length, elapsed, easing) = (p.ms, p.elapsed, p.easing);
            if length <= 0.0 || elapsed >= length {
                property_finish(cx, d, id);
                return if length <= 0.0 { elapsed } else { elapsed - length };
            }
            // Backwards -- in a reversed transition -- the value still goes from `from` to
            // `to`, but along the curve with its time run back: 1 - e(1 - t), so a
            // transition that eased in on the way there eases out on the way back.
            let at = elapsed / length;
            let k = if backward { 1.0 - ease(&easing, 1.0 - at) } else { ease(&easing, at) };
            property_put(cx, d, id, k);
            -1.0
        }
    }
}

/// The pass jumps to its end.
fn finish(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    let Some(a) = cx.tree.anims.get_mut(id.0) else { return };
    let backward = a.backward;
    match &mut a.what {
        AnimWhat::Sequential { kids, at } => {
            let (n, mut i) = (kids.len(), *at);
            while i < n {
                if let Some(k) = kid(cx, id, i) {
                    run_to_end(cx, d, k);
                }
                i += 1;
                if let Some(AnimWhat::Sequential { at, .. }) = cx.tree.anims.get_mut(id.0).map(|a| &mut a.what) {
                    *at = i;
                }
                if i < n
                    && let Some(next) = kid(cx, id, i)
                {
                    cx.tree.anim_rewind(next, backward);
                }
            }
        }
        AnimWhat::Parallel { kids, .. } => {
            let kids = kids.clone();
            for (i, k) in kids.into_iter().enumerate() {
                let done = matches!(cx.tree.anims.get(id.0).map(|a| &a.what), Some(AnimWhat::Parallel { done, .. }) if done.get(i).copied().unwrap_or(true));
                if !done {
                    run_to_end(cx, d, k);
                    if let Some(AnimWhat::Parallel { done, .. }) = cx.tree.anims.get_mut(id.0).map(|a| &mut a.what)
                        && let Some(x) = done.get_mut(i)
                    {
                        *x = true;
                    }
                }
            }
            cx.tree.parent_anim_land(id);
        }
        AnimWhat::Pause { ms, elapsed } => *elapsed = *ms,
        AnimWhat::Action { .. } => {
            advance(cx, d, id, 0.0);
        }
        AnimWhat::Anchor(_) => {
            cx.tree.anchor_put(id, 1.0);
            cx.tree.anchor_release(id);
        }
        AnimWhat::Property(p) => match p.how {
            PropHow::Spring(_) => crate::spring::spring_finish(cx, d, id),
            PropHow::Smoothed(_) => crate::spring::smoothed_finish(cx, d, id),
            _ => property_finish(cx, d, id),
        },
    }
}

/// Plays passes by `ms`, loops included. The ms left over once the last pass has ended, or
/// a negative number while one is still going.
pub(crate) fn run(cx: &mut Cx, d: Dispatch<'_>, id: AnimId, mut ms: f32) -> f32 {
    let Some(a) = cx.tree.anims.get(id.0) else { return ms };
    if a.loops == 0 {
        return ms;
    }
    loop {
        let Some(a) = cx.tree.anims.get_mut(id.0) else { return ms };
        if !a.begun {
            let backward = a.backward;
            begin(cx, d, id, backward);
            if let Some(a) = cx.tree.anims.get_mut(id.0) {
                a.begun = true;
            }
        }
        let left = advance(cx, d, id, ms);
        if left < 0.0 {
            return -1.0;
        }
        let Some(a) = cx.tree.anims.get_mut(id.0) else { return left };
        a.begun = false;
        a.loop_ += 1;
        if (a.loops > 0 && a.loop_ >= a.loops) || a.stopping {
            return left;
        }
        // A pass that took no time -- a loop of actions -- would otherwise go round
        // forever inside one frame. It goes round once a frame instead.
        if left >= ms {
            return -1.0;
        }
        ms = left;
    }
}

/// The pass that is running jumps to its end.
fn run_to_end(cx: &mut Cx, d: Dispatch<'_>, id: AnimId) {
    let Some(a) = cx.tree.anims.get(id.0) else { return };
    if !a.begun {
        let backward = a.backward;
        begin(cx, d, id, backward);
    }
    finish(cx, d, id);
    if let Some(a) = cx.tree.anims.get_mut(id.0) {
        a.begun = false;
        a.loop_ += 1;
    }
}

/// The top of a frame, for an animation nothing holds. `settled` is false until the
/// component has computed its bindings once. True when anything was written.
pub fn tick(cx: &mut Cx, d: Dispatch<'_>, id: AnimId, c: &Ctx, settled: bool) -> bool {
    let Some(a) = cx.tree.anims.get_mut(id.0) else { return false };
    if a.say_stop {
        a.say_stop = false;
        let f = a.on_stopped;
        fire(cx, d, f, Args::None);
    }
    let Some(a) = cx.tree.anims.get_mut(id.0) else { return false };
    if !a.running || !settled {
        return false;
    }
    if a.fresh {
        a.fresh = false;
        a.live = true;
        let (backward, f) = (a.start_backward, a.on_started);
        cx.tree.anim_rewind(id, backward);
        fire(cx, d, f, Args::None);
        if !cx.tree.anim_running_raw(id) {
            return false; // its own handler stopped it
        }
    }
    let Some(a) = cx.tree.anims.get_mut(id.0) else { return false };
    let ended = if a.completing {
        a.completing = false;
        run_to_end(cx, d, id);
        true
    } else if !a.paused {
        run(cx, d, id, c.dt * 1000.0) >= 0.0
    } else {
        return false;
    };
    let Some(a) = cx.tree.anims.get_mut(id.0) else { return true };
    if ended {
        let asked = a.stopping;
        (a.running, a.live, a.stopping) = (false, false, false);
        let (stopped, finished) = (a.on_stopped, a.on_finished);
        fire(cx, d, stopped, Args::None);
        if !asked {
            fire(cx, d, finished, Args::None);
        }
    } else if a.fast {
        cx.tree.want_fast_frame(); // the next one can be a fast frame (fast.rs)
    } else {
        cx.tree.want_next_frame();
    }
    true
}

impl Tree {
    fn anim_running_raw(&self, id: AnimId) -> bool {
        self.anims.get(id.0).is_some_and(|a| a.running)
    }

}
