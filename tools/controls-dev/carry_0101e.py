#!/usr/bin/env python3
"""The by-hand part of carrying DIL's eighth controls audit (2027-01-01g) after carry.py
(which merged 25 control files clean and left one conflict): what is C++ there, in Rust.

  - materialyou/progress_track.dil: the conflict beside its native wave (rdil's body kept,
    DIL's SightProbe added);
  - the themes' new lineSize(): its body;
  - controls/common/sight_probe.dil, new in DIL: written for rdil;
  - Tree::sight_* (crates/rdil-ui/src/sight.rs): DIL's dil::sight -- whether any of an item
    can be seen -- looked at as every frame ends;
  - a focused read-only editor asks for no frame (it woke the screen once a second to look
    at a clipboard it can paste nothing from).

DIL's private clipboard for a test screen has nothing to carry: a Screen here has no host,
and its editors' clipboard is the context's own already.

    python tools/controls-dev/carry_0101e.py
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from edit_lib2 import edit

R = os.path.normpath(os.path.join(HERE, "..", ".."))


def p(*a):
    return os.path.join(R, *a)


UI = ("crates", "rdil-ui", "src")

# ---- the conflict ---------------------------------------------------------------------------
edit(p("controls", "materialyou", "progress_track.dil"), [(
    """<<<<<<< rdil
        let amp = Theme::progress_amplitude(self.cx()) as f32;
        return rdil_ui::expressive::wave_line(x0 as f32, x1 as f32, y as f32, amp, wavelength as f32, phase as f32, ramp);
        }
=======
        return dil::expressive::wave_line((float)x0, (float)x1, (float)y, (float)Theme::progressAmplitude(),
                                          (float)wavelength, (float)phase, ramp);
    }

    // Moving only where it can be seen (sight.seen; sight_probe.dil). Last,
    // so that what is drawn keeps its place among the children.
    SightProbe { id: sight }
>>>>>>> dil-now
}
""",
    """        let amp = Theme::progress_amplitude(self.cx()) as f32;
        return rdil_ui::expressive::wave_line(x0 as f32, x1 as f32, y as f32, amp, wavelength as f32, phase as f32, ramp);
        }

    // Moving only where it can be seen (sight.seen; sight_probe.dil). Last,
    // so that what is drawn keeps its place among the children.
    SightProbe { id: sight }
}
""")])

# ---- lineSize() -----------------------------------------------------------------------------
for st in ("material", "materialyou", "cupertino"):
    edit(p("controls", st, "theme.dil"), [(
        "    // (dil::font::style_px). Written bare they changed with the app's\n",
        "    // (rdil_render::font::style_px). Written bare they changed with the app's\n"), (
        "        return dil::font::style_px((float)px);\n",
        "        return rdil_render::font::style_px(px as f32) as f64;\n")])

# ---- SightProbe -----------------------------------------------------------------------------
open(p("controls", "common", "sight_probe.dil"), "w", encoding="utf-8", newline="").write("""// SightProbe -- whether any of what it is written in can be seen: shown, not
// faded to nothing, and not wholly outside what clips it or outside its
// window (Tree::sight_seen, crates/rdil-ui/src/sight.rs).
//
//     SightProbe { id: sight }
//     NumberAnimation on sweep { running: art.indeterminate && art.visible && sight.seen }
//
// `visible` says the first of those only. A control that moves by itself
// -- BusyIndicator, LoadingIndicator, an indeterminate ProgressBar, a
// Skeleton -- went on asking for sixty frames a second on a SwipeView's page
// that was not the one up, scrolled out of a list, or in a box of opacity 0
// (controls audit 2027-01-01g). It fills what holds it, draws nothing and
// takes no press.

SightProbe : Item {
    id: probe

    property bool seen: true

    anchors.fill: parent
    Accessible.ignored: true

    // The tree says when the answer changed (Tree::sight_look, as a frame
    // ends); what it is now is asked then.
    function dil_told() { probe.dil_ask() }
    function dil_ask() native {
        let me = self.dil_root_item();
        let seen = self.cx().tree.sight_known(me);
        self.set_seen(seen);
    }
    function dil_watch() native {
        let (me, told) = (self.dil_root_item(), self.fire_dil_told_());
        self.cx().tree.sight_watch(me, told);
    }
    Component.onCompleted: { probe.dil_watch() }
    Component.onDestruction: native {
        let me = self.dil_root_item();
        self.cx().tree.sight_forget(me);
    }
}
""")

# ---- Tree::sight_* --------------------------------------------------------------------------
open(p(*UI, "sight.rs"), "w", encoding="utf-8", newline="").write("""//! Whether any of an item can be seen (DIL's `dil::sight`, dil.h): shown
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
""".replace("\n", "\r\n"))

edit(p(*UI, "lib.rs"), [("pub mod side;\n", "pub mod side;\npub mod sight;\n")])
edit(p(*UI, "item.rs"), [(
    """    pub(crate) flick_born: Vec<(ItemId, crate::input::Fire)>,
""",
    """    pub(crate) flick_born: Vec<(ItemId, crate::input::Fire)>,
    /// Items watched for whether any of them can be seen (sight.rs): the item, what is
    /// run when the answer changes, and the answer at the last look.
    pub(crate) sight_watch: Vec<(ItemId, crate::input::Fire, bool)>,
"""), (
    """            flick_born: Vec::new(),
""",
    """            flick_born: Vec::new(),
            sight_watch: Vec::new(),
""")])
edit(p(*UI, "grab.rs"), [(
    """pub fn end_of_frame(cx: &mut Cx, frame: &Ctx, d: Dispatch<'_>) {
""",
    """pub fn end_of_frame(cx: &mut Cx, frame: &Ctx, d: Dispatch<'_>) {
    // Who can be seen, with the places this frame gave them (sight.rs; DIL's dil::end()
    // looks there too).
    cx.tree.sight_look();
""")])

# ---- a read-only editor ---------------------------------------------------------------------
edit(p(*UI, "textinput.rs"), [(
    """    let wake = t.focused.then(|| if t.read_only { t.pasted_look + PASTE_LOOK } else { t.blink_from + (((c.time - t.blink_from) / BLINK_HALF).floor() + 1.0) * BLINK_HALF });
    if focused && c.time - t.pasted_look >= PASTE_LOOK {
""",
    """    // (one that is read only has no caret and can paste nothing, can_paste(): it asks for
    // no frame. It asked for the look at the clipboard, once a second for as long as it had
    // the focus -- a SpinBox's number after a click on it; controls audit 2027-01-01g.)
    let wake = (t.focused && !t.read_only).then(|| t.blink_from + (((c.time - t.blink_from) / BLINK_HALF).floor() + 1.0) * BLINK_HALF);
    if focused && !t.read_only && c.time - t.pasted_look >= PASTE_LOOK {
""")])
print("ok")
