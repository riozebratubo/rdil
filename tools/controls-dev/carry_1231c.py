#!/usr/bin/env python3
"""The by-hand part of carrying DIL's third controls audit of 2026-12-31 (after carry.py,
which merged 25 control files clean and left three with conflicts).

  - the three conflicts: the ToolTip's native body (centred over what it is about) and the
    two Material 2 themes' menuColor beside their native platform functions;
  - SplitView's dil_mirror() in Rust, and the runtime behind it: nav::split_mirror() and a
    row placed from the right;
  - Popup::center_on_anchor, and a hugging popup's right edge on its anchor's right to left.

    python tools/controls-dev/carry_1231c.py

Run once.
"""
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
bad = 0


def read(path):
    raw = open(os.path.join(ROOT, path), "rb").read()
    return raw.decode("utf-8").replace("\r\n", "\n"), b"\r\n" in raw


def write(path, text, crlf):
    open(os.path.join(ROOT, path), "wb").write((text.replace("\n", "\r\n") if crlf else text).encode("utf-8"))


def sub(path, old, new):
    global bad
    text, crlf = read(path)
    if text.count(old) != 1:
        bad += 1
        print("MISS (%d)" % text.count(old), path, old[:60].replace("\n", "|"))
        return
    write(path, text.replace(old, new), crlf)


def ours(path, fix):
    """Every conflict of `path` taken as it stands here, then `fix` (old, new) applied."""
    global bad
    text, crlf = read(path)
    text, n = re.subn(r"<<<<<<< rdil\n(.*?)=======\n.*?>>>>>>> dil-now\n", lambda m: m.group(1), text, flags=re.S)
    if n == 0:
        bad += 1
        print("no conflict in", path)
        return
    for old, new in fix:
        if text.count(old) != 1:
            bad += 1
            print("MISS (%d)" % text.count(old), path, old[:60].replace("\n", "|"))
            continue
        text = text.replace(old, new)
    write(path, text, crlf)


# ---- the conflicts --------------------------------------------------------------------
ours("controls/common/tool_tip.dil", [(
    "        p.hug = true; // as wide as what it says, not as wide as the control\n",
    "        p.hug = true; // as wide as what it says, not as wide as the control\n"
    "        p.center_on_anchor = true; // ...and centred over it\n")])
for style in ("material2", "materialp"):
    ours("controls/%s/theme.dil" % style, [(
        "    property color menuColor:            surfaceContainerHigh\n",
        "    property color menuColor:            raisedHigh\n")])

# ---- SplitView, right to left ---------------------------------------------------------
sub("controls/common/split_view.dil",
    "    function dil_mirror() native { dil::split_mirror(&self, self.dil_flip()); }\n",
    "    function dil_mirror() native {\n"
    "        let me = self.dil_root_item();\n"
    "        let flip = self.dil_flip_();\n"
    "        rdil_ui::nav::split_mirror(self.cx(), me, flip);\n"
    "    }\n")

NAV = "crates/rdil-ui/src/nav.rs"
sub(NAV,
    "    /// the display scale `size` is in the pixels of\n    scale: f32,\n",
    "    /// the display scale `size` is in the pixels of\n    scale: f32,\n"
    "    /// right to left: the first pane at the right (split_mirror)\n    mirrored: bool,\n")
sub(NAV, "handle_px: 0.0, scale: 0.0, replace: None });", "handle_px: 0.0, scale: 0.0, mirrored: false, replace: None });")
sub(NAV,
    "/// A new axis: the room is shared out again from scratch at the next split_place(), as on\n",
    "/// Right to left: a row's first pane is at the right-hand end of the box, the handles\n"
    "/// between as before. Takes effect at the next split_place(); a drag's distance is the\n"
    "/// control's to turn over (split_drag() counts toward the end).\n"
    "pub fn split_mirror(cx: &mut Cx, owner: ItemId, mirrored: bool) {\n"
    "    let i = split_entry(cx, owner);\n"
    "    cx.nav.splits[i].mirrored = mirrored;\n"
    "}\n\n"
    "/// A new axis: the room is shared out again from scratch at the next split_place(), as on\n")
sub(NAV,
    "    let mut at = 0.0f32;\n    for i in 0..n {\n        if is_shown[i] {\n            put(t, panes[i], at, s.size[i]);\n",
    "    // Right to left the panes of a row run from the box's right-hand edge (split_mirror):\n"
    "    // each is placed as far from that edge as it would be from the left one.\n"
    "    let flip = horizontal && s.mirrored;\n"
    "    let box_w = frame.w;\n"
    "    let mut at = 0.0f32;\n    for i in 0..n {\n        if is_shown[i] {\n"
    "            put(t, panes[i], if flip { box_w - at - s.size[i] } else { at }, s.size[i]);\n")
sub(NAV,
    "                put(t, h, at, handle_px);\n",
    "                put(t, h, if flip { box_w - at - handle_px } else { at }, handle_px);\n")

# ---- a popup over the middle of its anchor ---------------------------------------------
POP = "crates/rdil-ui/src/popup.rs"
sub(POP,
    "    /// anchored, but as wide as what is in it\n    pub hug: bool,\n",
    "    /// anchored, but as wide as what is in it\n    pub hug: bool,\n"
    "    /// anchored (and hugging): its middle over the anchor's middle rather than its leading\n"
    "    /// edge on the anchor's -- where every style puts a tooltip\n"
    "    pub center_on_anchor: bool,\n")
sub(POP, "            hug: false,\n            natural_width: false,\n",
    "            hug: false,\n            center_on_anchor: false,\n            natural_width: false,\n")
sub(POP,
    "                px = anchor.x;\n            }\n        }\n",
    "                // Its leading edge on the anchor's -- the right-hand ones right to left for\n"
    "                // one narrower or wider than its anchor (hug) -- or its middle over the\n"
    "                // anchor's (center_on_anchor).\n"
    "                px = if self.center_on_anchor {\n"
    "                    anchor.x + (anchor.w - w) * 0.5\n"
    "                } else if self.hug && rdil_text::i18n::is_rtl(&rdil_text::i18n::current_language()) {\n"
    "                    anchor.x + anchor.w - w\n"
    "                } else {\n"
    "                    anchor.x\n"
    "                };\n            }\n        }\n")

print("by hand: %d missed" % bad)
sys.exit(1 if bad else 0)
