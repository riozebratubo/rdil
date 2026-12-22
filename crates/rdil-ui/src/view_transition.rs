//! A positioner's `add`, `move` and `populate` transitions and a ListView's, the
//! ViewTransition (dil_view_transition.h, dil_view_transition.cpp).
//!
//! rdilc makes each transition once, as an animation of the component. A positioner may be
//! moving several items through it at once, each at its own point in time, so the
//! transition is not ticked: for every item on its way it is played again from the start,
//! up to where that item has got to, with its property animations writing into that item's
//! run instead of into a property. Those animations name [`prop`]'s tokens, which are
//! answered here and never reach the component.
//!
//! What such an animation moves is one of five things about the item: x and y, in dp from
//! the positioner's corner, which it places the item by; and opacity, scale and rotation,
//! which are painted over the item's own for as long as the run lasts ([`Tree::view_swap`]
//! around painting and hit testing). Without `to`, x and y go to where the positioner puts
//! the item -- ViewTransition.destination -- and the other three to the item's own value.
//!
//! A transitioner belongs to one item, the positioner or the view, and the tree keeps it
//! by that item's id.

use crate::Cx;
use crate::animation::{AnimId, AnimProp};
use crate::input::{Args, Dispatch, Fire};
use crate::item::{ItemId, Tree};
use crate::values::{Ctx, Rect, Vec2};
use std::collections::HashMap;
use std::rc::Rc;

/// The owner number of [`prop`]'s tokens: no component has it.
const VT_OWNER: u32 = u32::MAX;

pub const ADD: usize = 0;
pub const MOVE: usize = 1;
pub const POPULATE: usize = 2;
pub const REMOVE: usize = 3;
pub const DISPLACED: usize = 4;
pub const ADD_DISPLACED: usize = 5;
pub const REMOVE_DISPLACED: usize = 6;
pub const MOVE_DISPLACED: usize = 7;

pub const X: usize = 0;
pub const Y: usize = 1;
pub const OPACITY: usize = 2;
pub const SCALE: usize = 3;
pub const ROTATION: usize = 4;

/// ViewTransition.*, for the item a transition is being played for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewTransitionInfo {
    /// ViewTransition.index
    pub index: i32,
    /// ViewTransition.destination, dp
    pub x: f32,
    pub y: f32,
    /// ViewTransition.targetIndexes: the children that were new when the run began
    pub targets: Rc<Vec<i32>>,
}

/// What a property animation in a transition moves, by which of the five.
pub fn prop(which: usize) -> AnimProp {
    let f = |op: u32| Fire { owner: VT_OWNER, index: which as u32 * 3 + op };
    AnimProp { write: f(0), read: f(1), target: Some(f(2)), channels: 0, fast_write: None }
}

#[derive(Clone, Debug)]
struct Run {
    item: ItemId,
    kind: usize,
    ended: bool,
    index: i32,
    /// ms
    elapsed: f32,
    start: [f32; 5],
    shown: [f32; 5],
    /// dp
    dest: [f32; 2],
    targets: Rc<Vec<i32>>,
    // The run this one replaced, while it is still moving opacity, scale or rotation that
    // this one's transition does not. Played alongside, from where it had got to, for the
    // properties in carry_mask only.
    carry_kind: usize,
    carry_mask: u8,
    carry_index: i32,
    carry_elapsed: f32,
    carry_start: [f32; 5],
    carry_targets: Rc<Vec<i32>>,
}

impl Run {
    fn new(item: ItemId) -> Run {
        Run { item, kind: ADD, ended: false, index: 0, elapsed: 0.0, start: [0.0; 5], shown: [0.0; 5], dest: [0.0; 2], targets: Rc::default(), carry_kind: 0, carry_mask: 0, carry_index: 0, carry_elapsed: 0.0, carry_start: [0.0; 5], carry_targets: Rc::default() }
    }
}

#[derive(Clone, Copy, Debug)]
struct Seen {
    item: ItemId,
    /// dp: where it was last laid out
    x: f32,
    y: f32,
    /// laid out this pass
    mark: bool,
    /// laid out the pass before
    laid: bool,
}

#[derive(Debug, Default)]
pub struct ViewTransitioner {
    /// The transitions, any of which may be missing, and which of the five each moves:
    /// bit 1 << which.
    pub trans: [Option<AnimId>; 8],
    pub moves: [u8; 8],
    /// The bindings inside the transitions that read ViewTransition.*, evaluated for the
    /// item about to be played: asked with [`Args::ViewTransition`].
    pub setup: Option<Fire>,
    runs: Vec<Run>,
    /// where each item's run is in `runs`
    run_at: HashMap<ItemId, usize>,
    seen: Vec<Seen>,
    seen_at: HashMap<ItemId, usize>,
    /// this pass: the indexes of the children that are new
    added: Vec<i32>,
    added_shared: Option<Rc<Vec<i32>>>,
    /// the run being played
    cur: Option<Run>,
    scale: f32,
    populated: bool,
    first: bool,
}

impl ViewTransitioner {
    pub fn running(&self) -> bool {
        !self.runs.is_empty()
    }

    fn reindex_runs(&mut self) {
        self.run_at = self.runs.iter().enumerate().map(|(i, r)| (r.item, i)).collect();
    }

    /// The last run is moved into its place: nothing goes by the runs' order.
    fn erase_run(&mut self, i: usize) {
        self.run_at.remove(&self.runs[i].item);
        self.runs.swap_remove(i);
        if let Some(r) = self.runs.get(i) {
            self.run_at.insert(r.item, i);
        }
    }

    fn write(&mut self, which: usize, v: f32) {
        if let Some(c) = &mut self.cur
            && which < 5
        {
            c.shown[which] = v;
        }
    }
}

impl Tree {
    /// The transitioner of a positioner or a view, made the first time it is asked for.
    pub fn view_transitioner(&mut self, id: ItemId) -> &mut ViewTransitioner {
        self.transitioners.or_insert_with(id, Default::default)
    }

    /// A PropertyAction in a transition: sets one of the five for the item being played.
    pub fn view_transition_set(&mut self, id: ItemId, which: usize, v: f32) {
        if let Some(t) = self.transitioners.get_mut(&id) {
            t.write(which, v);
        }
    }

    /// The top of a frame: time moves on for every item on its way. True while any is,
    /// which is when the positioner needs laying out again.
    pub fn view_transition_step(&mut self, id: ItemId, dt: f32) -> bool {
        let Some(t) = self.transitioners.get_mut(&id) else { return false };
        for r in &mut t.runs {
            r.elapsed += dt * 1000.0;
            r.carry_elapsed += dt * 1000.0;
        }
        if t.runs.is_empty() {
            return false;
        }
        let items: Vec<ItemId> = t.runs.iter().map(|r| r.item).collect();
        for it in items {
            self.repaint(it); // what is painted over it changed, moved or not
        }
        self.want_next_frame();
        true
    }

    pub(crate) fn vt_has(&self, id: ItemId, kind: usize) -> bool {
        self.transitioners.get(&id).and_then(|t| t.trans[kind]).and_then(|a| self.animation(a)).is_some_and(|a| a.enabled)
    }

    pub(crate) fn vt_running(&self, id: ItemId, item: ItemId) -> bool {
        self.transitioners.get(&id).is_some_and(|t| t.run_at.get(&item).is_some_and(|&i| !t.runs[i].ended))
    }

    pub(crate) fn vt_forget(&mut self, id: ItemId, item: ItemId) {
        if let Some(t) = self.transitioners.get_mut(&id)
            && let Some(&i) = t.run_at.get(&item)
        {
            t.erase_run(i);
        }
    }

    /// Around painting and taps: the opacity, scale and rotation runs show, swapped with
    /// the items' own. Called twice.
    pub(crate) fn view_swap(&mut self, id: ItemId) {
        let Some(t) = self.transitioners.get_mut(&id) else { return };
        for r in &mut t.runs {
            let m = t.moves[r.kind] | r.carry_mask;
            let Some(n) = self.nodes.get_mut(r.item.0) else { continue };
            if m & (1 << OPACITY) != 0 {
                std::mem::swap(&mut n.opacity, &mut r.shown[OPACITY]);
            }
            if m & (1 << SCALE) != 0 {
                std::mem::swap(&mut n.scale, &mut r.shown[SCALE]);
            }
            if m & (1 << ROTATION) != 0 {
                std::mem::swap(&mut n.rotation, &mut r.shown[ROTATION]);
            }
        }
    }

    /// ...for every transitioner at once: around a hit test. Called twice.
    pub(crate) fn view_swap_all(&mut self) {
        if self.transitioners.is_empty() {
            return;
        }
        let ids: Vec<ItemId> = self.transitioners.keys().copied().collect();
        for id in ids {
            self.view_swap(id);
        }
    }

    /// A run for `item`, replacing any it has: what moves starts where the item is shown
    /// now -- where an earlier run left it, where it was last laid out (`was`), or its
    /// corner -- and what does not move is where it will be.
    fn vt_begin(&mut self, id: ItemId, item: ItemId, kind: usize, index: i32, dest: [f32; 2], was: Option<[f32; 2]>) {
        let Some((opacity, scale, rotation)) = self.get(item).map(|n| (n.opacity, n.scale, n.rotation)) else { return };
        let Some(t) = self.transitioners.get_mut(&id) else { return };
        let old = t.run_at.get(&item).copied();
        let mut n = Run::new(item);
        n.kind = kind;
        n.index = index;
        n.dest = dest;
        let added = &t.added;
        n.targets = t.added_shared.get_or_insert_with(|| Rc::new(added.clone())).clone();

        let moved = t.moves[kind];
        let own = [dest[0], dest[1], opacity, scale, rotation];
        for w in 0..5 {
            let mut from = own[w];
            if moved & (1 << w) != 0 {
                if let Some(o) = old {
                    from = t.runs[o].shown[w];
                } else if w == X || w == Y {
                    from = was.map_or(0.0, |p| p[w]);
                }
            }
            n.start[w] = from;
            n.shown[w] = from;
        }

        // What the run being replaced still moves and this one does not -- a populate's
        // fade, caught by a move -- goes on as it was going.
        if let Some(o) = old.map(|o| &t.runs[o])
            && !o.ended
        {
            let looks = (1 << OPACITY) | (1 << SCALE) | (1 << ROTATION);
            let left = t.moves[o.kind] & looks & !moved;
            if left != 0 && o.kind != kind {
                n.carry_kind = o.kind;
                n.carry_mask = left;
                n.carry_index = o.index;
                n.carry_elapsed = o.elapsed;
                n.carry_targets = o.targets.clone();
                n.carry_start = o.start;
            } else if o.carry_mask & !moved != 0 {
                n.carry_kind = o.carry_kind;
                n.carry_mask = o.carry_mask & !moved;
                n.carry_index = o.carry_index;
                n.carry_elapsed = o.carry_elapsed;
                n.carry_targets = o.carry_targets.clone();
                n.carry_start = o.carry_start;
            }
        }

        match old {
            Some(o) => t.runs[o] = n,
            None => {
                t.run_at.insert(item, t.runs.len());
                t.runs.push(n);
            }
        }
        self.want_next_frame();
    }

    /// A ListView's: told what to play. Positions in px.
    pub(crate) fn vt_start(&mut self, id: ItemId, item: ItemId, kind: usize, index: i32, from: Vec2, dest: Vec2, scale: f32) {
        if !self.vt_has(id, kind) {
            return;
        }
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let Some(t) = self.transitioners.get_mut(&id) else { return };
        t.scale = scale;
        t.added.clear();
        t.added_shared = None;
        self.vt_begin(id, item, kind, index, [dest.x / scale, dest.y / scale], Some([from.x / scale, from.y / scale]));
    }

    /// Before a positioner places anything: which of its children are new, and which it no
    /// longer holds at all, which are forgotten.
    pub(crate) fn vt_scan(&mut self, id: ItemId, c: &Ctx) {
        if !self.transitioners.contains_key(&id) {
            return;
        }
        let kids: Vec<(ItemId, bool)> = self.get(id).map_or_else(Vec::new, |n| n.kids().iter().map(|&k| (k, self.get(k).is_some_and(|n| n.laid_out()))).collect());
        let held: std::collections::HashSet<ItemId> = kids.iter().map(|k| k.0).collect();
        let Some(t) = self.transitioners.get_mut(&id) else { return };
        t.scale = if c.scale > 0.0 { c.scale } else { 1.0 };
        t.first = !t.populated;
        t.populated = true;
        t.added.clear();
        t.added_shared = None;
        t.seen.retain(|s| held.contains(&s.item));
        for s in &mut t.seen {
            s.mark = false;
        }
        t.seen_at = t.seen.iter().enumerate().map(|(i, s)| (s.item, i)).collect();
        t.runs.retain(|r| held.contains(&r.item));
        t.reindex_runs();
        for (i, &(k, laid_out)) in kids.iter().enumerate() {
            if laid_out && !t.seen_at.get(&k).is_some_and(|&s| t.seen[s].laid) {
                t.added.push(i as i32);
            }
        }
    }

    /// After placing: what was not laid out this time is not shown, and a run that has
    /// ended, or whose item is not shown, is over.
    pub(crate) fn vt_done(&mut self, id: ItemId) {
        let Some(t) = self.transitioners.get_mut(&id) else { return };
        for s in &mut t.seen {
            s.laid = s.mark;
        }
        let (seen, seen_at) = (&t.seen, &t.seen_at);
        t.runs.retain(|r| !r.ended && seen_at.get(&r.item).is_some_and(|&s| seen[s].laid));
        t.reindex_runs();
    }
}

/// Where the positioner `id` shows `item`, its child `index`, which it places at `r`.
pub(crate) fn shown_rect(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, item: ItemId, index: i32, r: Rect) -> Rect {
    if !cx.tree.transitioners.contains_key(&id) {
        return r;
    }
    let frame = cx.tree.frame(id);
    let at = Vec2 { x: r.x - frame.x, y: r.y - frame.y };
    let p = place(cx, d, id, item, index, at);
    Rect { x: frame.x + p.x, y: frame.y + p.y, w: r.w, h: r.h }
}

fn place(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, item: ItemId, index: i32, at: Vec2) -> Vec2 {
    let Some(t) = cx.tree.transitioners.get(&id) else { return at };
    let scale = t.scale;
    let dest = [at.x / scale, at.y / scale];
    let s = t.seen_at.get(&item).map(|&i| (i, t.seen[i]));
    let (first, has_run) = (t.first, t.run_at.contains_key(&item));
    let was = s.map(|(_, s)| [s.x, s.y]);
    if first {
        if cx.tree.vt_has(id, POPULATE) && !has_run {
            cx.tree.vt_begin(id, item, POPULATE, index, dest, None);
        }
    } else if !s.is_some_and(|(_, s)| s.laid) {
        if cx.tree.vt_has(id, ADD) {
            cx.tree.vt_begin(id, item, ADD, index, dest, was);
        }
    } else if s.is_some_and(|(_, s)| (s.x - dest[0]).abs() * scale > 0.5 || (s.y - dest[1]).abs() * scale > 0.5) {
        // Moved by more than half a pixel: less is the same place worked out again.
        if cx.tree.vt_has(id, MOVE) {
            cx.tree.vt_begin(id, item, MOVE, index, dest, was);
        } else if let Some(t) = cx.tree.transitioners.get_mut(&id)
            && let Some(&r) = t.run_at.get(&item)
        {
            t.runs[r].dest = dest; // still on its way: to where it goes now
        }
    }

    let Some(t) = cx.tree.transitioners.get_mut(&id) else { return at };
    match s {
        Some((i, _)) => {
            t.seen[i].x = dest[0];
            t.seen[i].y = dest[1];
            t.seen[i].mark = true;
        }
        None => {
            t.seen_at.insert(item, t.seen.len());
            t.seen.push(Seen { item, x: dest[0], y: dest[1], mark: true, laid: false });
        }
    }
    let Some(&r) = t.run_at.get(&item) else { return at };
    play(cx, d, id, r);
    let Some(t) = cx.tree.transitioners.get(&id) else { return at };
    Vec2 { x: t.runs[r].shown[X] * t.scale, y: t.runs[r].shown[Y] * t.scale }
}

/// A ListView's: where `item`, placed at `dest` (px), is shown now; None when it is not on
/// its way. Plays the run up to now.
pub(crate) fn shown(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, item: ItemId, dest: Vec2) -> Option<Vec2> {
    let t = cx.tree.transitioners.get_mut(&id)?;
    let r = *t.run_at.get(&item)?;
    let scale = t.scale;
    t.runs[r].dest = [dest.x / scale, dest.y / scale];
    play(cx, d, id, r);
    let t = cx.tree.transitioners.get_mut(&id)?;
    let run = t.runs.get(r)?;
    if run.ended {
        t.erase_run(r);
        return Some(dest);
    }
    Some(Vec2 { x: run.shown[X] * scale, y: run.shown[Y] * scale })
}

/// One transition, from the start up to `elapsed` ms, into `into`'s shown values: what is
/// left of it in ms, or 0 and more once it has ended (or there is none).
fn play_one(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, into: &mut Run, kind: usize, index: i32, elapsed: f32, targets: Rc<Vec<i32>>) -> f32 {
    let Some(t) = cx.tree.transitioners.get_mut(&id) else { return 0.0 };
    let (Some(anim), setup) = (t.trans[kind], t.setup) else { return 0.0 };
    t.cur = Some(into.clone());
    if let Some(f) = setup {
        let mut args = Args::ViewTransition(Box::new(ViewTransitionInfo { index, x: into.dest[0], y: into.dest[1], targets }));
        d(cx, f, &mut args);
    }
    cx.tree.anim_rewind(anim, false);
    let mut mine = |cx: &mut Cx, f: Fire, args: &mut Args| {
        if f.owner != VT_OWNER {
            return d(cx, f, args);
        }
        let (which, op) = ((f.index / 3) as usize, f.index % 3);
        let Args::Values { v, ok } = args else { return };
        let Some(t) = cx.tree.transitioners.get_mut(&id) else { return };
        match op {
            0 => t.write(which, v[0]),
            1 => (v[0], *ok) = (t.cur.as_ref().map_or(0.0, |c| c.shown[which]), true),
            _ => {
                // Where a property goes when the animation does not say.
                let Some((item, dest)) = t.cur.as_ref().map(|c| (c.item, c.dest)) else { return };
                let own = cx.tree.get(item).map_or([0.0; 3], |n| [n.opacity, n.scale, n.rotation]);
                (v[0], *ok) = (if which < 2 { dest[which] } else { own[which - 2] }, true);
            }
        }
    };
    let left = crate::animation::run(cx, &mut mine, anim, elapsed);
    if let Some(c) = cx.tree.transitioners.get_mut(&id).and_then(|t| t.cur.take()) {
        into.shown = c.shown;
    }
    left
}

fn play(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, at: usize) {
    let Some(mut r) = cx.tree.transitioners.get(&id).and_then(|t| t.runs.get(at).cloned()) else { return };
    // What the replaced run still moves, first.
    let mut carried = true;
    if r.carry_mask != 0 {
        let mut c = Run::new(r.item);
        c.dest = r.dest;
        c.start = r.carry_start;
        c.shown = r.carry_start;
        carried = play_one(cx, &mut *d, id, &mut c, r.carry_kind, r.carry_index, r.carry_elapsed, r.carry_targets.clone()) >= 0.0;
        for w in 0..5 {
            if r.carry_mask & (1 << w) != 0 {
                r.start[w] = c.shown[w];
            }
        }
        if carried {
            r.carry_mask = 0; // where it ended is where this run holds it
        }
    }
    r.shown = r.start;
    let (kind, index, elapsed, targets) = (r.kind, r.index, r.elapsed, r.targets.clone());
    let left = play_one(cx, d, id, &mut r, kind, index, elapsed, targets);
    if left >= 0.0 && carried {
        r.ended = true;
        r.shown[X] = r.dest[0];
        r.shown[Y] = r.dest[1];
    }
    if let Some(t) = cx.tree.transitioners.get_mut(&id)
        && let Some(slot) = t.runs.get_mut(at)
    {
        *slot = r;
    }
}
