//! Whether any of an item can be seen (DIL's `dil::sight`, dil.h): shown
//! ([`Tree::effective_visible`]), not see-through to nothing (an opacity of 0 on it or on
//! anything holding it), and not wholly outside something that clips it or outside its
//! tree's root -- a page of a SwipeView that is not the one up, a row scrolled out of a
//! list. `visible` alone says none of the last two, and a control that moves by itself (a
//! BusyIndicator, an indeterminate ProgressBar, a Skeleton) kept the whole screen drawing
//! sixty times a second where nobody could see it (controls audit 2027-01-01g). Under a
//! rotation, a scale or a `transform:` the frames say too little, and the answer is yes.
//!
//! The controls' SightProbe (controls/common/sight_probe.dil) watches: it is told, through
//! the tree's notes, when the answer changes -- looked at as every frame ends
//! ([`Tree::sight_look`], from `grab::end_of_frame`), so with the places this frame's
//! layout gave.

use crate::input::{Args, Fire};
use crate::item::{ItemId, Tree};

impl Tree {
    /// Whether any of `id` can be seen.
    pub fn sight_seen(&self, id: ItemId) -> bool {
        if !self.effective_visible(id) {
            return false;
        }
        let mut turned = false;
        let mut top = id;
        let mut at = Some(id);
        while let Some(it) = at {
            let Some(n) = self.nodes.get(it.0) else { return false };
            if n.opacity <= 0.0 {
                return false;
            }
            turned = turned || self.transformed(it);
            top = it;
            at = n.parent;
        }
        let Some(r) = self.nodes.get(id.0).map(|n| n.frame) else { return false };
        // Not placed yet, or drawn somewhere its frame does not say.
        if turned || r.w <= 0.0 || r.h <= 0.0 {
            return true;
        }
        let mut at = self.nodes.get(id.0).and_then(|n| n.parent);
        while let Some(it) = at {
            let Some(n) = self.nodes.get(it.0) else { break };
            // What clips, and the tree's root: its window.
            if self.clips(it) || it == top {
                let c = n.frame;
                if c.w > 0.0 && c.h > 0.0 && (r.x >= c.x + c.w || r.x + r.w <= c.x || r.y >= c.y + c.h || r.y + r.h <= c.y) {
                    return false;
                }
            }
            at = n.parent;
        }
        true
    }

    /// `told` runs when whether `item` can be seen changes (and once at the first look if it
    /// cannot): the control then asks [`Tree::sight_known`].
    pub fn sight_watch(&mut self, item: ItemId, told: Fire) {
        if let Some(w) = self.sight_watch.iter_mut().find(|w| w.0 == item) {
            w.1 = told;
            return;
        }
        self.sight_watch.push((item, told, true));
    }

    pub fn sight_forget(&mut self, item: ItemId) {
        self.sight_watch.retain(|w| w.0 != item);
    }

    /// What the last look found for a watched item; true for one nobody watches.
    pub fn sight_known(&self, item: ItemId) -> bool {
        self.sight_watch.iter().find(|w| w.0 == item).map_or(true, |w| w.2)
    }

    /// As a frame ends: every watched item looked at where this frame put it, and those
    /// whose answer changed told (through the notes, so in the next frame, which is asked for).
    pub fn sight_look(&mut self) {
        if self.sight_watch.is_empty() {
            return;
        }
        let mut told = Vec::new();
        for i in 0..self.sight_watch.len() {
            let (item, fire, was) = self.sight_watch[i];
            let now = self.sight_seen(item);
            if now != was {
                self.sight_watch[i].2 = now;
                told.push(fire);
            }
        }
        if !told.is_empty() {
            self.notes.extend(told.into_iter().map(|f| (f, Args::None)));
            self.want_next_frame();
        }
    }
}
