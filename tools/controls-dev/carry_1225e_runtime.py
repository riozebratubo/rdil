#!/usr/bin/env python3
"""The runtime and compiler side of DIL's controls review of 2026-12-25e, in rdil:

  - `Dil.application.keyboardNavigation`: whether the keyboard is what is in
    use (a key going down, or a focus no pointer gave; a pointer's press turns
    it off) -- what a control's visualFocus asks besides the focus;
  - `Dil.platform.dragThreshold`: the touch slop in dp;
  - a style's base (controls/<style>/base.txt), read wherever the style's
    directory is looked in before common/.

    python tools/controls-dev/carry_1225e_runtime.py

Exact-text edits; run once (a second run misses them all).
"""
import os
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
bad = 0


def sub(rel, old, new):
    global bad
    p = os.path.join(ROOT, rel.replace("/", os.sep))
    raw = open(p, "rb").read()
    crlf = b"\r\n" in raw
    t = raw.decode("utf-8").replace("\r\n", "\n")
    if t.count(old) != 1:
        bad += 1
        print("MISS (%d) %s: %s" % (t.count(old), rel, old.strip().splitlines()[0][:80]))
        return
    t = t.replace(old, new)
    if crlf:
        t = t.replace("\n", "\r\n")
    open(p, "wb").write(t.encode("utf-8"))


UI = "crates/rdil-ui/src/"

# ---- the flag: kept with the focus (the Tree's), where set_focus can write it ----------
sub(UI + "focus.rs", """    /// how the focus last came to an item: 1 by Tab, -1 by Backtab, 0 any other way
    arrival: i32,
""", """    /// how the focus last came to an item: 1 by Tab, -1 by Backtab, 0 any other way
    arrival: i32,
    /// Whether the keyboard is what is in use (DIL's app::keyboard_navigation()): true
    /// from a key going down, and from anything taking the focus that no pointer gave
    /// it; false from a pointer's press. `Dil.application.keyboardNavigation`.
    keyboard_nav: bool,
    /// bumped when it changes: part of the app's version (screen::app::version)
    nav_version: u32,
    /// a pointer's press, move or release is being routed now (input::route)
    pointer_dispatch: u32,
""")
sub(UI + "focus.rs", """    /// `focus = on`.
    pub fn set_focus(&mut self, id: ItemId, on: bool) {
        if on {
            self.focus.arrival = 0;
        }
""", """    /// Whether the keyboard is what is in use: see `FocusState::keyboard_nav`.
    pub fn keyboard_navigation(&self) -> bool {
        self.focus.keyboard_nav
    }

    pub fn set_keyboard_navigation(&mut self, on: bool) {
        if self.focus.keyboard_nav != on {
            self.focus.keyboard_nav = on;
            self.focus.nav_version = self.focus.nav_version.wrapping_add(1);
        }
    }

    /// Counted with the app's state version: a binding on `keyboardNavigation` runs off it.
    pub fn keyboard_navigation_version(&self) -> u32 {
        self.focus.nav_version
    }

    /// Round the routing of a pointer's press, move or release: a focus given meanwhile
    /// is the pointer's, and shows no ring.
    pub(crate) fn pointer_dispatch(&mut self, routing: bool) {
        self.focus.pointer_dispatch = if routing { self.focus.pointer_dispatch + 1 } else { self.focus.pointer_dispatch.saturating_sub(1) };
    }

    /// `focus = on`.
    pub fn set_focus(&mut self, id: ItemId, on: bool) {
        if on {
            self.focus.arrival = 0;
            // A focus no pointer gave -- a handler's forceActiveFocus(), `focus: true` --
            // shows as the keyboard's does: only what a click or a tap focused goes
            // without its ring.
            if self.focus.pointer_dispatch == 0 {
                self.set_keyboard_navigation(true);
            }
        }
""")
sub(UI + "input.rs", """            Queued::Key(k) => {
                crate::focus::deliver(cx, d, c, root, k);
                continue;
            }
""", """            Queued::Key(k) => {
                if k.press {
                    cx.tree.set_keyboard_navigation(true);
                }
                crate::focus::deliver(cx, d, c, root, k);
                continue;
            }
""")
sub(UI + "input.rs", """            InputKind::Press => press(cx, d, c, root, e),
            InputKind::Move => move_or_release(cx, d, c, root, e, false),
            InputKind::Release => move_or_release(cx, d, c, root, e, true),
""", """            InputKind::Press => {
                cx.tree.set_keyboard_navigation(false);
                cx.tree.pointer_dispatch(true);
                press(cx, d, c, root, e);
                cx.tree.pointer_dispatch(false);
            }
            InputKind::Move => {
                cx.tree.pointer_dispatch(true);
                move_or_release(cx, d, c, root, e, false);
                cx.tree.pointer_dispatch(false);
            }
            InputKind::Release => {
                cx.tree.pointer_dispatch(true);
                move_or_release(cx, d, c, root, e, true);
                cx.tree.pointer_dispatch(false);
            }
""")
sub(UI + "input.rs", """pub fn drag_threshold(c: &Ctx) -> f32 {
    8.0 * c.scale
}
""", """pub fn drag_threshold(c: &Ctx) -> f32 {
    DRAG_THRESHOLD_DP * c.scale
}

/// The same in dp: `Dil.platform.dragThreshold`, what a control that takes a drag of its
/// own measures it by.
pub const DRAG_THRESHOLD_DP: f32 = 8.0;
""")
sub(UI + "screen.rs", """    pub fn active(cx: &Cx) -> bool {
        cx.facts.state == State::Active
    }

    pub fn version(cx: &Cx) -> u32 {
        cx.facts.state_version
    }
""", """    pub fn active(cx: &Cx) -> bool {
        cx.facts.state == State::Active
    }

    /// Whether the keyboard is what is in use (`Dil.application.keyboardNavigation`): the
    /// Tree keeps it, with the focus.
    pub fn keyboard_navigation(cx: &Cx) -> bool {
        cx.tree.keyboard_navigation()
    }

    pub fn version(cx: &Cx) -> u32 {
        cx.facts.state_version.wrapping_add(cx.tree.keyboard_navigation_version())
    }
""")
sub(UI + "cx.rs", """        self.globals_epoch.get().wrapping_add(self.facts.epoch()).wrapping_add(rdil_text::i18n::version())""",
    """        self.globals_epoch.get().wrapping_add(self.facts.epoch()).wrapping_add(self.tree.keyboard_navigation_version()).wrapping_add(rdil_text::i18n::version())""")

# ---- the compiler's table of platform facts, and how each is read in Rust ---------------
T = "rdilc/src/sema/tables.rs"
sub(T, """    PlatformProp { ns: "Application", name: "active", ty: TypeKind::Bool, geometry: false, read: "dil::app::active()", version: "dil::app::version()", elem: TypeKind::Unknown, value_type: None },
""", """    PlatformProp { ns: "Application", name: "active", ty: TypeKind::Bool, geometry: false, read: "dil::app::active()", version: "dil::app::version()", elem: TypeKind::Unknown, value_type: None },
    PlatformProp { ns: "Application", name: "keyboardNavigation", ty: TypeKind::Bool, geometry: false, read: "dil::app::keyboard_navigation()", version: "dil::app::version()", elem: TypeKind::Unknown, value_type: None },
""")

if bad:
    print("%d miss(es)" % bad)
sys.exit(1 if bad else 0)
