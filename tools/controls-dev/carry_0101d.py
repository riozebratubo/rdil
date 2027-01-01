#!/usr/bin/env python3
"""The by-hand part of carrying DIL's seventh controls audit (2027-01-01g) after carry.py
(which merged all 31 control files clean): what DIL changed in its runtime and compiler,
written in Rust.

  - the accessibility walk is cut at the window: a shut Drawer's rows, a BottomSheet's rows
    below a short window's edge, are not nodes;
  - an EditableToolBar's piece under its pinned end items is left out of the tree;
  - Screen.reduceMotion: the system's "reduce motion", from every host;
  - the linter's a11y-no-name also finds a Slider, Dial, Tumbler or SpinBox with no name.

    python tools/controls-dev/carry_0101d.py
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

# ---- the accessibility walk ----------------------------------------------------------------
edit(p(*UI, "a11y.rs"), [(
    """        if a.ignored {
            return;
        }
""",
    """        // (covered: an EditableToolBar's piece under its pinned end items, which a tap in
        // the middle of its box would press instead; controls audit 2027-01-01g)
        if a.ignored || t.toolbar_covers(id) {
            return;
        }
"""), (
    """    let top = Down { parent: None, layer: None, shift: Vec2::default(), clip: EVERYWHERE, turned: false };
    let modal = layers.iter().rposition(|l| l.modal);
    if modal.is_none() {
        walk(t, root, top, &mut out);
    }
    for l in &layers[modal.unwrap_or(0)..] {
        walk(t, l.tree, Down { layer: Some(l.layer), shift: l.shift, ..top }, &mut out);
    }
""",
    """    // Nothing outside the window: a shut Drawer keeps its panel laid out just past the
    // edge, and a BottomSheet taller than a short window runs off its bottom. Their rows
    // were nodes no one could see, and a tap in the middle of one lands outside the window
    // (controls audit 2027-01-01g).
    let window = t.get(root).map(|n| n.frame).filter(|f| f.w > 0.0 && f.h > 0.0).unwrap_or(EVERYWHERE);
    let top = Down { parent: None, layer: None, shift: Vec2::default(), clip: window, turned: false };
    let modal = layers.iter().rposition(|l| l.modal);
    if modal.is_none() {
        walk(t, root, top, &mut out);
    }
    for l in &layers[modal.unwrap_or(0)..] {
        // A layer's frames are its own; `shift` takes them to the screen.
        let clip = Rect { x: window.x - l.shift.x, y: window.y - l.shift.y, ..window };
        walk(t, l.tree, Down { layer: Some(l.layer), shift: l.shift, clip, ..top }, &mut out);
    }
"""),
])

# ---- the tool bar: which pieces are under the end items -------------------------------------
edit(p(*UI, "toolbar.rs"), [(
    """    edit_right: f32,
""",
    """    edit_right: f32,
    /// the pieces whose middle is under the pinned end items: not a screen reader's
    covered: Vec<ItemId>,
"""), (
    """cut: Vec::new(), edit_right: -1.0, rtl: false,""",
    """cut: Vec::new(), edit_right: -1.0, covered: Vec::new(), rtl: false,"""), (
    """    let mut wake = TreeWake(false);
    if !s.editing {
        if s.edit_right != -1.0 {
""",
    """    // A piece whose middle is under the end items is not a screen reader's: its box was told
    // whole, and the tap a reader makes in the middle of it pressed the end item drawn over
    // it (controls audit 2027-01-01g).
    {
        let over = s.backdrop.is_some_and(|bd| s.aside_of(bd) == Some(true));
        let mut covered = Vec::new();
        if over {
            for &it in s.placed.iter().flatten() {
                let f = cx.tree.frame(it);
                let mid = f.x + f.w * 0.5;
                if if s.rtl { mid < edge + gap } else { mid > edge - gap } {
                    covered.push(it);
                }
            }
        }
        if covered != s.covered {
            cx.tree.toolbars.bars[b].covered = covered;
        }
    }
    let mut wake = TreeWake(false);
    if !s.editing {
        if s.edit_right != -1.0 {
"""), (
    """impl Tree {
""",
    """impl Tree {
    /// Whether `it` is a bar's piece drawn under its pinned end items (the a11y walk's).
    pub(crate) fn toolbar_covers(&self, it: ItemId) -> bool {
        self.toolbars.bars.iter().any(|s| s.covered.contains(&it))
    }

"""),
])

# ---- Screen.reduceMotion ----------------------------------------------------------------------
edit(p(*UI, "screen.rs"), [(
    """    pub dark: bool,
    /// 0xAABBGGRR, 0 when the platform has none
""",
    """    pub dark: bool,
    /// the system's "reduce motion": Windows' "Animation effects" off, Android's "Remove
    /// animations", reduce motion on macOS, GNOME's enable-animations off
    pub reduce_motion: bool,
    /// 0xAABBGGRR, 0 when the platform has none
"""), (
    """            dark: false,
            accent: 0,
""",
    """            dark: false,
            reduce_motion: false,
            accent: 0,
"""), (
    """    set_dark(cx, m.dark);
""",
    """    set_dark(cx, m.dark);
    set_reduce_motion(cx, m.reduce_motion);
"""), (
    """pub fn set_accent(cx: &mut Cx, packed: u32) {
""",
    """pub fn set_reduce_motion(cx: &mut Cx, reduce: bool) {
    let f = &mut cx.facts;
    if f.metrics.reduce_motion != reduce {
        f.metrics.reduce_motion = reduce;
        f.bump();
    }
}

pub fn set_accent(cx: &mut Cx, packed: u32) {
"""),
])
edit(p(*UI, "desktop.rs"), [(
    """    pub dark: bool,
    pub accent: u32,
""",
    """    pub dark: bool,
    /// the system's "reduce motion"
    pub reduce_motion: bool,
    pub accent: u32,
"""), (
    """font_scale: 1.0, dark: false, accent: 0,""",
    """font_scale: 1.0, dark: false, reduce_motion: false, accent: 0,"""), (
    """        crate::screen::set_dark(cx, self.dark);
""",
    """        crate::screen::set_dark(cx, self.dark);
        crate::screen::set_reduce_motion(cx, self.reduce_motion);
"""),
])
edit(p("rdilc", "src", "sema", "tables.rs"), [(
    """    PlatformProp { ns: "Screen", name: "darkMode", ty: TypeKind::Bool, geometry: false, read: "dil::screen::metrics().dark", version: "dil::screen::version()", elem: TypeKind::Unknown, value_type: None },
""",
    """    PlatformProp { ns: "Screen", name: "darkMode", ty: TypeKind::Bool, geometry: false, read: "dil::screen::metrics().dark", version: "dil::screen::version()", elem: TypeKind::Unknown, value_type: None },
    PlatformProp { ns: "Screen", name: "reduceMotion", ty: TypeKind::Bool, geometry: false, read: "dil::screen::metrics().reduce_motion", version: "dil::screen::version()", elem: TypeKind::Unknown, value_type: None },
"""),
])
edit(p("rdilc", "src", "emit", "mod.rs"), [(
    """            ("Screen", "darkMode") => ("screen::metrics(cx).dark".to_string(), screen_v),
""",
    """            ("Screen", "darkMode") => ("screen::metrics(cx).dark".to_string(), screen_v),
            ("Screen", "reduceMotion") => ("screen::metrics(cx).reduce_motion".to_string(), screen_v),
"""),
])

# Windows
edit(p("crates", "rdil-sys", "src", "win.rs"), [(
    """/// SPI_GETWHEELSCROLLLINES: lines a notch; -1 for "a screen at a time".
""",
    """/// SPI_GETCLIENTAREAANIMATION: Settings > Accessibility > Visual effects > "Animation
/// effects". Off is the system's reduce motion; on where it cannot be read.
pub fn client_area_animation() -> bool {
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut on: BOOL = 1;
    // SAFETY: a BOOL to write.
    if unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut BOOL as *mut c_void, 0) } == 0 {
        return true;
    }
    on != 0
}

/// SPI_GETWHEELSCROLLLINES: lines a notch; -1 for "a screen at a time".
"""),
])
edit(p("crates", "rdil-host-windows", "src", "win32.rs"), [(
    """    pub text_scale: f32,
    /// 0xAABBGGRR, 0 for none
""",
    """    pub text_scale: f32,
    /// "Animation effects" off
    pub reduce_motion: bool,
    /// 0xAABBGGRR, 0 for none
"""), (
    """SystemTheme { dark: false, text_scale: 1.0, accent: 0,""",
    """SystemTheme { dark: false, text_scale: 1.0, reduce_motion: false, accent: 0,"""), (
    """    // AccentColor is 0xAABBGGRR, the packing rdil's colours use.
""",
    """    t.reduce_motion = !w::client_area_animation();
    // AccentColor is 0xAABBGGRR, the packing rdil's colours use.
"""),
])
edit(p("crates", "rdil-host-windows", "src", "app.rs"), [(
    """        self.desktop.dark = now.dark;
        self.desktop.font_scale = now.text_scale;
""",
    """        self.desktop.dark = now.dark;
        self.desktop.reduce_motion = now.reduce_motion;
        self.desktop.font_scale = now.text_scale;
"""),
])

# macOS: the appearance already reads it
edit(p("crates", "rdil-host-macos", "src", "app.rs"), [(
    """    let a = mac_app::appearance();
    d.dark = a.dark;
""",
    """    let a = mac_app::appearance();
    d.dark = a.dark;
    d.reduce_motion = a.reduce_motion;
"""),
])

# Linux
edit(p("crates", "rdil-host-linux", "src", "portal.rs"), [(
    """    pub dark: bool,
    /// GNOME's text-scaling-factor, 1.0 elsewhere
""",
    """    pub dark: bool,
    /// GNOME's enable-animations off
    pub reduce_motion: bool,
    /// GNOME's text-scaling-factor, 1.0 elsewhere
"""), (
    """("org.gnome.desktop.interface", "text-scaling-factor")] {""",
    """("org.gnome.desktop.interface", "text-scaling-factor"), ("org.gnome.desktop.interface", "enable-animations")] {"""), (
    """            ("org.gnome.desktop.interface", "text-scaling-factor") => {
""",
    """            ("org.gnome.desktop.interface", "enable-animations") => t.reduce_motion = v.bool() == Some(false),
            ("org.gnome.desktop.interface", "text-scaling-factor") => {
"""),
])
edit(p("crates", "rdil-host-linux", "src", "app.rs"), [(
    """    d.dark = t.dark;
    d.accent = t.accent;
""",
    """    d.dark = t.dark;
    d.reduce_motion = t.reduce_motion;
    d.accent = t.accent;
"""),
])

# Android: Settings.Global's animator_duration_scale at 0, read with the displays
edit(p("crates", "rdil-host-android", "src", "config.rs"), [(
    """    font_scale: f32,
    dark: bool,
}
""",
    """    font_scale: f32,
    dark: bool,
    /// "Remove animations": the animator duration scale at 0
    reduce_motion: bool,
}
"""), (
    """Config { density_dpi: 160, font_scale: 1.0, dark: false }""",
    """Config { density_dpi: 160, font_scale: 1.0, dark: false, reduce_motion: false }"""), (
    """    screen::set_dark(cx, c.dark);
""",
    """    screen::set_dark(cx, c.dark);
    screen::set_reduce_motion(cx, c.reduce_motion);
"""), (
    """        if full {
            s.sig = sig;
            s.next_full = now + 5.0;
        }
        s.c = c;
    });
""",
    """        if full {
            s.sig = sig;
            s.next_full = now + 5.0;
        }
    });
    // Settings > Accessibility > Remove animations (or the developer options' animator
    // scale at "off"): not in the Configuration, so read with the displays.
    if full {
        c.reduce_motion = read_reduce_motion(env, a);
    }
    STATE.with(|s| s.borrow_mut().c = c);
"""), (
    """// ---- reading it all ----------------------------------------------------------------------------------
""",
    """/// Settings.Global's animator_duration_scale is 0 (a string: "0" or "0.0"). False where it
/// is not set or cannot be read.
fn read_reduce_motion(env: Env, a: &Activity) -> bool {
    let scale = (|| {
        let cr = env.obj(&a.object, c"getContentResolver", c"()Landroid/content/ContentResolver;", &[])?;
        let global = env.class(c"android/provider/Settings$Global")?;
        let key = env.jstring("animator_duration_scale")?;
        let v = env.s_obj(&global, c"getString", c"(Landroid/content/ContentResolver;Ljava/lang/String;)Ljava/lang/String;", &[Val::L(&cr), Val::L(&key)])?;
        env.text(&v).trim().parse::<f32>().ok()
    })();
    scale == Some(0.0)
}

// ---- reading it all ----------------------------------------------------------------------------------
"""),
])

# ---- the linter ----------------------------------------------------------------------------
edit(p("rdilc", "src", "lint.rs"), [(
    """                    if empty {
                        self.say(
                            "a11y-no-name",
                            el.loc,
                            format!("this {iname} has no text, so a screen reader has nothing to call it; give it `Accessible.name`"),
                        );
                    }
                }
""",
    """                    if empty {
                        self.say(
                            "a11y-no-name",
                            el.loc,
                            format!("this {iname} has no text, so a screen reader has nothing to call it; give it `Accessible.name`"),
                        );
                    }
                }
                // A control that says its value and nothing of what the value is (controls
                // audit 2027-01-01g): "60", not "Volume, 60".
                const VALUED: [&str; 4] = ["Slider", "Dial", "Tumbler", "SpinBox"];
                if VALUED.contains(&iname.as_str()) && !named {
                    self.say(
                        "a11y-no-name",
                        el.loc,
                        format!("this {iname} tells a screen reader its value and not what the value is of; give it `Accessible.name`"),
                    );
                }
"""),
])
print("ok")
