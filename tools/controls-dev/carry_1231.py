#!/usr/bin/env python3
"""The by-hand part of carrying DIL's controls audit of 2026-12-31 (after carry.py).

carry.py brought what is plain .dil: the styles' themes, neu's art, the text boxes, the
SpinBox's drawn signs and the rest. Here:

  - its conflict, Dialog's native present(), and MenuItem's native dil_sayIcon, in Rust;
  - the runtime under them: Popup::natural_min, nav::menu_item_icon;
  - rdilc: a ToolBar's children (bar_ink, bar_buttons, bar_labels), and a GridLayout's
    place no longer behind its children's sizes (a layout cycle that was none);
  - the Windows host: a docked bar docked again when its scale moves;
  - the guides (three-way, as carry.py does the controls).

    python tools/controls-dev/carry_1231.py

Run once.
"""
import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
DIL = os.path.normpath(os.path.join(ROOT, "..", "dil"))
bad = 0


def read(path):
    raw = open(os.path.join(ROOT, path), "rb").read()
    return raw.decode("utf-8").replace("\r\n", "\n"), b"\r\n" in raw


def write(path, t, crlf):
    open(os.path.join(ROOT, path), "wb").write((t.replace("\n", "\r\n") if crlf else t).encode("utf-8"))


def sub(path, old, new):
    global bad
    t, crlf = read(path)
    if t.count(old) != 1:
        bad += 1
        print("MISS (%d) %s: %s" % (t.count(old), path, old.strip().splitlines()[0][:80]))
        return
    write(path, t.replace(old, new), crlf)


# ---- Dialog: rdil's side of the conflict, with the new line --------------------------

DIALOG = "controls/common/dialog.dil"
t, crlf = read(DIALOG)
t, n = re.subn(r"<<<<<<< rdil\n(.*?)=======\n.*?>>>>>>> dil-now\n", lambda m: m.group(1), t, flags=re.S)
if n != 1:
    bad += 1
    print("MISS: dialog.dil's conflict (%d)" % n)
write(DIALOG, t, crlf)
sub(DIALOG, "        p.natural_width = desktop;\n",
    "        p.natural_width = desktop;\n        p.natural_min = least;\n")
sub(DIALOG, "        let (margin, modal) = (self.margin() as f32, self.modal());\n        let (scrim",
    "        let (margin, modal) = (self.margin() as f32, self.modal());\n"
    "        let least = self.minimum_width() as f32;\n        let (scrim")

POPUP = "crates/rdil-ui/src/popup.rs"
sub(POPUP, "    pub natural_width: bool,\n",
    "    pub natural_width: bool,\n"
    "    /// ...and the least that width is, in dp (0: none): a dialog of a short title over a\n"
    "    /// field that fills was as narrow as its buttons\n"
    "    pub natural_min: f32,\n")
sub(POPUP, "            natural_width: false,\n", "            natural_width: false,\n            natural_min: 0.0,\n")
sub(POPUP, "            con.max_w = measure(free).w.min(con.max_w);\n",
    "            // A pixel over what it measured: a text laid out at exactly its own width\n"
    "            // wrapped when the sums on the way down came out a hair under it -- a dialog\n"
    "            // as wide as its title showed the title on two lines (controls audit\n"
    "            // 2026-12-31).\n"
    "            let own = measure(free).w.ceil() + 1.0;\n"
    "            con.max_w = own.max(self.natural_min * scale).min(con.max_w);\n")

# ---- MenuItem: the icon's column ----------------------------------------------------

ITEM = "controls/common/menu_item.dil"
sub(ITEM, "its rows: dil_sayIcon, dil::menu_item_icon)", "its rows: dil_sayIcon, nav::menu_item_icon)")
sub(ITEM, """        dil::menu_item_icon(&self, self.dil_hasIcon(),
            +[](void* p_, bool v_) { static_cast<decltype(&self)>(p_)->set_dil_iconColumn(v_); });
    }
""", """        let (me, has, set) = (self.dil_root_item(), self.dil_has_icon_(), self.fire_dil_set_icon_column_());
        self.with_dispatch(|cx, d| rdil_ui::nav::menu_item_icon(cx, d, me, has, set));
    }
    function dil_setIconColumn(on: bool) { dil_iconColumn = on }
""")

NAV = "crates/rdil-ui/src/nav.rs"
sub(NAV, "    /// takes the highlight with it (menu_item_leave).\n    lit: bool,\n",
    "    /// takes the highlight with it (menu_item_leave).\n    lit: bool,\n"
    "    /// menu_item_icon(): whether it draws an icon, and how it is told (`(on: bool)`) that\n"
    "    /// some row of its menu does\n"
    "    has_icon: bool,\n    set_column: Option<Fire>,\n")
sub(NAV, "submenu, text, lit: false });\n}\n",
    "submenu, text, lit: false, has_icon: false, set_column: None });\n}\n"
    """
/// The row says whether it draws an icon before its text, and every row of the same menu is
/// told (`set_column`) whether any of them does: those with none then keep the icon's room,
/// so the rows' texts start in one line -- "Copy" with an icon stood further in than "Paste"
/// without (controls audit 2026-12-31). Said again whenever the row's icon comes or goes.
pub fn menu_item_icon(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, has: bool, set_column: Fire) {
    let Some(&i) = cx.nav.menu_item_at.get(&me) else { return };
    let e = &mut cx.nav.menu_items[i];
    (e.has_icon, e.set_column) = (has, Some(set_column));
    let item = e.item;
    let Some(column) = parent_of(&cx.tree, item) else { return };
    // The rows of one menu are the registered ones under its column. Told from a copy: a
    // setter may lay rows out, never add or drop one.
    let rows: Vec<MenuItemEntry> = cx.nav.menu_items.iter().filter(|o| parent_of(&cx.tree, o.item) == Some(column)).copied().collect();
    let any = rows.iter().any(|o| o.has_icon);
    for o in rows {
        if o.set_column.is_some() {
            call(cx, &mut *d, o.set_column, Call::new().flag(any));
        }
    }
}
""")

# ---- rdilc: a ToolBar's children ----------------------------------------------------

SLOTS = "rdilc/src/sema/slots.rs"
sub(SLOTS, "//! theme_scroll_bars(), theme_texts(), resolve_fed_blocks(), check_slots().\n",
    "//! theme_scroll_bars(), theme_texts(), resolve_fed_blocks(), check_slots(), bar_buttons(),\n"
    "//! bar_labels().\n")
sub(SLOTS, "fn theme_read(loc", "pub(super) fn theme_read(loc")
sub(SLOTS, "    /// What a scroll bar is drawn with, when the screen did not say",
    """    /// The ToolBar `e` is written straight into (not one of its slots), if it is.
    fn bar_of(&self, f: &File, e: ElemId) -> Option<ElemId> {
        let el = f.elem(e);
        let p = el.parent.filter(|_| el.slot_name.is_empty())?;
        self.based_on(f, self.decl.components.get(&f.elem(p).kind).copied(), "ToolBar").then_some(p)
    }

    /// A Button written straight into a ToolBar stands at its own height in the middle of the
    /// bar, unless it says how it is placed: a row stretches what it holds across, which is
    /// what a ToolButton and a Label are for and made a filled Button a slab as tall as the
    /// bar -- a 64 dp disc of a "Save" in a footer (controls audit 2026-12-31).
    pub fn bar_buttons(&mut self, f: &mut File) {
        for e in self.info().elements.clone() {
            let of = f.elem(e).instance_of;
            if !self.based_on(f, of, "Button") || ["ToolButton", "DelayToolButton", "MenuBarItem"].iter().any(|n| self.based_on(f, of, n)) || self.bar_of(f, e).is_none() {
                continue;
            }
            let said = f.elem(e).props.iter().any(|a| matches!(a.name.as_str(), "alignment" | "height" | "stretch") || a.name.starts_with("Layout.") || a.name.starts_with("anchors."));
            if said {
                continue;
            }
            let loc = f.elem(e).loc;
            let mut v = Expr::new(ExprKind::StringLit, loc);
            v.text = "center".into();
            f.elem_mut(e).props.push(Assignment { loc, name: "alignment".into(), value: Some(Box::new(v)), ..Assignment::default() });
        }
    }

    /// A Label at either end of a ToolBar keeps clear of the bar's edge
    /// (Theme.toolBarLabelInset on its outer side, where the style has one): the bar's own
    /// padding is the little a ToolButton needs round its disc, and a footer's "3 items" began
    /// 4 dp from the screen's edge (controls audit 2026-12-31). Not one that says its own
    /// padding or width.
    pub fn bar_labels(&mut self, f: &mut File) {
        if !self.theme_has(f, "toolBarLabelInset") {
            return;
        }
        for e in self.info().elements.clone() {
            if !self.based_on(f, f.elem(e).instance_of, "Label") {
                continue;
            }
            let Some(bar) = self.bar_of(f, e) else { continue };
            let row = || f.elem(bar).children.iter().copied().filter(|&ch| f.elem(ch).slot_name.is_empty() && !f.elem(ch).repeat);
            let (first, last) = (row().next() == Some(e), row().last() == Some(e));
            let said = f.elem(e).props.iter().any(|a| matches!(a.name.as_str(), "padding" | "horizontalPadding" | "leftPadding" | "rightPadding" | "width"));
            if said {
                continue;
            }
            // Its outer side only: a title after the navigation button stays where it was
            // beside it. (Left and right as written: a bar laid out right to left keeps the
            // inset on the inner side.)
            let loc = f.elem(e).loc;
            for (end, side) in [(first, "leftPadding"), (last, "rightPadding")] {
                if end {
                    f.elem_mut(e).props.push(Assignment { loc, name: side.into(), value: Some(Box::new(theme_read(loc, "toolBarLabelInset"))), ..Assignment::default() });
                }
            }
        }
    }

    /// Whether the style's Theme has a property of that name.
    pub(super) fn theme_has(&self, f: &File, name: &str) -> bool {
        self.find_global("Theme").is_some_and(|t| f.globals[t.idx()].props.iter().any(|tp| tp.name == name))
    }

    /// What a scroll bar is drawn with, when the screen did not say""")
sub("rdilc/src/sema/component.rs", "        self.theme_texts(f, c);\n",
    "        self.theme_texts(f, c);\n        self.bar_buttons(f);\n        self.bar_labels(f);\n")

MAT = "rdilc/src/sema/material.rs"
sub(MAT, "//! material_read(), roles_project().\n", "//! bar_ink(), material_read(), roles_project().\n")
sub(MAT, "use super::models::model_rev_deps;\nuse super::run::Sema;\n",
    "use super::lower::declares_overlay;\nuse super::models::model_rev_deps;\nuse super::run::Sema;\nuse super::slots::theme_read;\n")
sub(MAT, """value: Some(Box::new(clone_expr(w.value.as_deref().expect("a write's value")))), ..Assignment::default() });
                }
""", """value: Some(Box::new(clone_expr(w.value.as_deref().expect("a write's value")))), ..Assignment::default() });
                } else if what == "foreground"
                    && let Some(token) = self.bar_ink(f, e)
                {
                    // Nobody above wrote one: a Label or a ToolButton on a tool bar is drawn
                    // in the bar's own ink, where the style has one.
                    let loc = f.elem(e).loc;
                    add.push(Assignment { loc, name: dotted, value: Some(Box::new(theme_read(loc, token))), ..Assignment::default() });
                }
""")
sub(MAT, "    /// A read of `Material.<what>`, from `from` up.\n",
    """    /// The Theme colour a Label or a ToolButton standing on a ToolBar (or a LargeTopAppBar)
    /// is drawn in when no Material.foreground is written on it or above it:
    /// Theme.toolBarLabelColor, Theme.toolBarButtonColor. A style whose bars are not the
    /// page's colour (a primary-coloured bar) says there what reads on them; the bar's
    /// children had the page's ink, dark on indigo (controls audit 2026-12-31). None for
    /// anything else, for what stands in a popup written inside the bar (a Dialog under a
    /// ToolButton is its own surface), and for a style whose Theme has no such colour.
    fn bar_ink(&self, f: &File, e: ElemId) -> Option<&'static str> {
        const POPUPS: &[&str] = &["Menu", "Dialog", "MessageDialog", "Popup", "Drawer", "FileDialog", "FolderDialog", "ColorDialog", "Window", "ToolTip", "BottomSheet"];
        let of = f.elem(e).instance_of;
        let token = if self.based_on(f, of, "Label") {
            "toolBarLabelColor"
        } else if self.based_on(f, of, "ToolButton") || self.based_on(f, of, "DelayToolButton") {
            "toolBarButtonColor"
        } else {
            return None;
        };
        if !self.theme_has(f, token) {
            return None;
        }
        let mut up = f.elem(e).parent;
        while let Some(x) = up {
            let c = self.decl.components.get(&f.elem(x).kind).copied();
            if let Some(ci) = c {
                if self.based_on(f, c, "ToolBar") || self.based_on(f, c, "LargeTopAppBar") {
                    return Some(token);
                }
                if declares_overlay(f, &f.components[ci.idx()]) || POPUPS.iter().any(|p| self.based_on(f, c, p)) {
                    return None;
                }
            }
            up = f.elem(x).parent;
        }
        None
    }

    /// A read of `Material.<what>`, from `from` up.
""")

sub("rdilc/src/sema/layout_model.rs", """                    // Column widths come from every child, so this is blunt on purpose.
                    for k in [Avw, Rx, Ry, Rw, Rh] {
                        let nk = n(&b, k);
                        for pk2 in [Avw, Rx, Ry, Rw] {
                            let t = pn(&b, pk2);
                            b.g.edge(nk, t);
                        }
""", """                    // Column widths come from every child, so this is blunt on purpose. Where
                    // the grid is moves its children and sizes none of them: with the grid's
                    // place behind a child's size too, a grid in a window's footer (a
                    // NavigationBar) made the window's body margin, which reads the footer's
                    // height, depend on itself through the footer's y -- a layout cycle that
                    // was none (controls audit 2026-12-31).
                    for k in [Avw, Rx, Ry, Rw, Rh] {
                        let nk = n(&b, k);
                        for pk2 in [Avw, Rx, Ry, Rw] {
                            if matches!(pk2, Rx | Ry) && !matches!(k, Rx | Ry) {
                                continue;
                            }
                            let t = pn(&b, pk2);
                            b.g.edge(nk, t);
                        }
""")

# ---- the Windows host: a docked bar at a new scale ------------------------------------

BAR = "crates/rdil-host-windows/src/appbar.rs"
sub(BAR, "    monitor: isize,\n    /// its strip is the shell's",
    "    monitor: isize,\n    /// px per dp when last docked: at another it docks again (prepare_window)\n"
    "    pub scale: f32,\n    /// its strip is the shell's")
sub(BAR, "monitor: 0, reserved: false,", "monitor: 0, scale: 0.0, reserved: false,")
sub(BAR, "    let t = ((a.thickness * s).round() as i32).max(1);\n    let mut strip = mon.rect;\n",
    "    let t = ((a.thickness * s).round() as i32).max(1);\n"
    "    n.wins[k].appbar.scale = n.window_scale(k, n.main_scale, n.main_dpi);\n    let mut strip = mon.rect;\n")
sub("crates/rdil-host-windows/src/windows.rs",
    "        // its own width and height written again by the .dil: what the window is\n        let main_s",
    """        // A docked bar's strip is its thickness in dp: docked again at the new scale, or it
        // kept the old one's pixels.
        let nw = &mut self.wins[k];
        if st.docked() && nw.appbar.applied && (s - nw.appbar.scale).abs() > 0.0005 {
            nw.pending |= WANT_DOCK;
        }
        // its own width and height written again by the .dil: what the window is
        let main_s""")

# ---- the 2026-12-25 probe: full boxes, said -------------------------------------------

sub("tests/controls/screens/fix-probe.dil", "    TimeSpinner { id: ts; x: 0; y: 260 }\n",
    """    // Full boxes, said: by itself a TimeSpinner goes compact when the screen
    // (Screen.width, a phone's here whatever the test's window) is narrower
    // than its row (2026-12-31), and this checks the full box's width.
    TimeSpinner { id: ts; x: 0; y: 260; stacked: false }
""")

# ---- the guides ---------------------------------------------------------------------

for name in ("01-styles-and-theme.md", "04-text.md", "07-containers.md", "09-popups-dialogs-menus.md"):
    rel = "docs/dil_controls/" + name
    base = subprocess.run(["git", "show", "HEAD:" + rel], cwd=DIL, capture_output=True, check=True).stdout
    theirs = open(os.path.join(DIL, rel), "rb").read()
    ours, crlf = read("docs/controls/" + name)
    with tempfile.TemporaryDirectory() as tmp:
        paths = []
        for tag, data in (("ours", ours.encode("utf-8")), ("base", base), ("theirs", theirs)):
            paths.append(os.path.join(tmp, tag))
            open(paths[-1], "wb").write(data.replace(b"\r\n", b"\n"))
        r = subprocess.run(["git", "merge-file", "-p"] + paths, capture_output=True)
    if r.returncode != 0:
        bad += 1
        print("CONFLICT", name)
        continue
    write("docs/controls/" + name, r.stdout.decode("utf-8"), crlf)

sys.exit(1 if bad else 0)
