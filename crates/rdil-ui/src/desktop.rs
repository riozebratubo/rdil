//! The desktop layer every desktop host shares (DIL's dil_desktop.cpp): the density a
//! real display has at the style's desktop factor, the zoom, the window's rectangle as the
//! screen, the insets, what the system says (font scale, dark, accent), the app's
//! lifecycle as the window says it, and the assets a desktop app carries or ships beside.
//! The system's fonts are each host's own.
//!
//! Lengths: `screen` is window px; `scale()` folds the zoom in, so their quotient is dp.

use crate::input::{InputEvent, InputKind, LEFT_BUTTON, PointerDevice};
use crate::item::Tree;
use crate::{Cx, Rect};
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Insets {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Debug)]
pub struct Desktop {
    /// Theme.desktopScale: dp per 1/96 in on a real display
    pub factor: f32,
    pub insets: Insets,
    pub density: i32,
    /// physical dots per inch, for Screen.pixelDensity
    pub px_per_inch: f32,
    pub zoom: f32,
    /// empty: the whole viewport
    pub screen: Rect,
    pub font_scale: f32,
    pub dark: bool,
    /// the system's "reduce motion"
    pub reduce_motion: bool,
    pub accent: u32,
    pub accent_palette: [u32; 7],
}

impl Default for Desktop {
    fn default() -> Desktop {
        Desktop { factor: 0.8, insets: Insets::default(), density: 160, px_per_inch: 160.0, zoom: 1.0, screen: Rect::default(), font_scale: 1.0, dark: false, reduce_motion: false, accent: 0, accent_palette: [0; 7] }
    }
}

impl Desktop {
    pub fn set_density(&mut self, dpi: i32) {
        self.density = if !(120..=1280).contains(&dpi) { 160 } else { dpi };
        self.px_per_inch = self.density as f32;
    }

    pub fn set_desktop_factor(&mut self, f: f32) {
        self.factor = f.clamp(0.25, 4.0);
    }

    /// A real display of `dpi`: dp = 1/96 in, times the desktop factor. The Material
    /// metrics (48 dp buttons) are a phone's touch sizes, where 1 dp is 1/160 in, so a
    /// desktop draws them smaller. At 0.8, 96 dpi -> density 128, 144 dpi -> 192.
    pub fn set_real_display(&mut self, dpi: i32) {
        let dpi = if !(48..=768).contains(&dpi) { 96 } else { dpi };
        self.density = (dpi as f32 * 160.0 / 96.0 * self.factor + 0.5) as i32;
        self.px_per_inch = dpi as f32;
        self.zoom = 1.0;
        self.insets = Insets::default();
    }

    pub fn set_zoom(&mut self, z: f32) {
        self.zoom = if z > 0.0 { z } else { 1.0 };
    }

    /// dp -> window px
    pub fn scale(&self) -> f32 {
        self.density as f32 / 160.0 * self.zoom
    }

    pub fn screen(&self, display: Rect) -> Rect {
        if self.screen.w > 0.0 && self.screen.h > 0.0 { self.screen } else { display }
    }

    /// The screen less the insets; the whole screen edge to edge.
    pub fn safe_area(&self, cx: &Cx, display: Rect) -> Rect {
        let full = self.screen(display);
        if crate::screen::platform::edge_to_edge(cx) {
            return full;
        }
        let z = self.zoom;
        let (l, t, r, b) = (self.insets.left as f32 * z, self.insets.top as f32 * z, self.insets.right as f32 * z, self.insets.bottom as f32 * z);
        let (w, h) = (full.w - l - r, full.h - t - b);
        if w <= 0.0 || h <= 0.0 {
            return full;
        }
        Rect { x: full.x + l, y: full.y + t, w, h }
    }

    /// What a .dil reads as Screen.*: the screen in dp, the insets, the density, the
    /// system's settings.
    pub fn push_screen(&self, cx: &mut Cx, display: Rect) {
        let s = self.scale();
        let dens = self.density as f32 / 160.0;
        let full = self.screen(display);
        crate::screen::set_size(cx, full.w / s, full.h / s);
        crate::screen::set_insets(cx, self.insets.left as f32 / dens, self.insets.top as f32 / dens, self.insets.right as f32 / dens, self.insets.bottom as f32 / dens);
        crate::screen::set_density(cx, dens, self.px_per_inch / 25.4);
        crate::screen::set_font_scale(cx, self.font_scale);
        crate::screen::set_dark(cx, self.dark);
        crate::screen::set_reduce_motion(cx, self.reduce_motion);
        crate::screen::set_accent(cx, self.accent);
        crate::screen::set_accent_palette(cx, self.accent_palette);
    }
}

/// The app's lifecycle as the window says it (DIL's dil::desktop::set_lifecycle): on
/// becoming active the clipboard is looked at again; leaving it, the settings go to disk.
pub fn set_lifecycle(cx: &mut Cx, st: crate::screen::app::State) {
    let was = crate::screen::app::state(cx);
    crate::screen::app::set_state(cx, st);
    if st == crate::screen::app::State::Active && was != crate::screen::app::State::Active {
        crate::screen::clipboard::poll(cx);
    }
    if st != crate::screen::app::State::Active {
        crate::settings::flush(cx);
    }
}

// ---- assets ------------------------------------------------------------------------------

thread_local! {
    static ROOTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
static PAK: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();

pub fn add_asset_root(dir: &str) {
    ROOTS.with(|r| {
        let mut r = r.borrow_mut();
        if !r.iter().any(|d| d == dir) {
            r.push(dir.to_string());
        }
    });
}

pub fn asset_roots() -> Vec<String> {
    ROOTS.with(|r| r.borrow().clone())
}

/// The assets the app carries or ships beside it (dil_pack.cpp's format): Windows'
/// DILASSETS resource, Linux's dil.assets file.
pub fn set_embedded_assets(data: &'static [u8]) {
    let _ = PAK.set(data);
}

fn rd32(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

/// The entry called `path` in the embedded pak.
pub fn pak_lookup(path: &str) -> Option<&'static [u8]> {
    let pak = *PAK.get()?;
    if pak.len() < 12 || &pak[..4] != b"DILP" {
        return None;
    }
    let count = rd32(&pak[8..]);
    let mut p = 12usize;
    for _ in 0..count {
        if p + 2 > pak.len() {
            return None;
        }
        let len = u16::from_le_bytes([pak[p], pak[p + 1]]) as usize;
        if p + 2 + len + 8 > pak.len() {
            return None;
        }
        let off = rd32(&pak[p + 2 + len..]) as usize;
        let sz = rd32(&pak[p + 2 + len + 4..]) as usize;
        if &pak[p + 2..p + 2 + len] == path.as_bytes() {
            return pak.get(off..off + sz);
        }
        p += 2 + len + 8;
    }
    None
}

/// The desktop's asset reader: the app's pak first, then each root in the order added.
pub fn read_asset(path: &str) -> Option<Vec<u8>> {
    if let Some(d) = pak_lookup(path) {
        return Some(d.to_vec());
    }
    for root in asset_roots() {
        if let Ok(b) = std::fs::read(format!("{root}/{path}"))
            && !b.is_empty()
        {
            return Some(b);
        }
    }
    None
}

// ---- pointer input -----------------------------------------------------------------------

/// A pointer transition the window saw, held for the frame.
#[derive(Clone, Copy, Debug)]
pub struct Change {
    pub down: bool,
    pub x: f32,
    pub y: f32,
    pub button: u8,
    pub mods: i32,
}

/// The mouse as a window's messages left it, for the next frame.
#[derive(Clone, Debug, Default)]
pub struct PointerInput {
    pub x: f32,
    pub y: f32,
    pub valid: bool,
    /// the level, for a drag
    pub left_down: bool,
    /// true for exactly the frame after the down
    pub right_clicked: bool,
    /// notches since the frame last read them
    pub wheel_x: f32,
    pub wheel_y: f32,
    /// the keys the last wheel message said were held; -1 none
    pub wheel_mods: i32,
    /// every button is a press, not only the left
    pub all_buttons: bool,
    pub changes: Vec<Change>,
    /// --log-input: each button, to the log
    pub log_buttons: bool,
}
/// One pointer event to the tree.
pub fn push(t: &mut Tree, kind: InputKind, id: i32, x: f32, y: f32, time: f64, device: PointerDevice, button: u8, pressure: f32) {
    t.push_input(InputEvent { kind, device, button, id, x, y, pressure, time, ..InputEvent::default() });
}

/// Where the mouse stands for the frame, as the tree last heard: the button that pressed
/// the point (0 none), where it was, whether it is hovering.
#[derive(Clone, Copy, Debug, Default)]
pub struct MouseState {
    pub held: u8,
    pub at: (f32, f32),
    pub hovering: bool,
}

/// The pointer as the transitions the window saw: a press, a move, a release, each in
/// order and each with its button, then a hover if nothing is held. One mouse, one point:
/// the first button down presses it, only that button's release lets it go.
pub fn feed_pointer(inp: &mut PointerInput, st: &mut MouseState, t: f64, tree: &mut Tree) {
    let changes = std::mem::take(&mut inp.changes);
    for c in changes {
        let b = if c.button != 0 { c.button } else { LEFT_BUTTON };
        if c.down {
            if st.held != 0 {
                continue;
            }
            if c.mods >= 0 {
                tree.set_held_modifiers(c.mods);
            }
            push(tree, InputKind::Press, 0, c.x, c.y, t, PointerDevice::Mouse, b, 1.0);
            st.held = b;
            st.at = (c.x, c.y);
            st.hovering = false;
        } else {
            if st.held != b {
                continue;
            }
            if (c.x, c.y) != st.at {
                push(tree, InputKind::Move, 0, c.x, c.y, t, PointerDevice::Mouse, b, 1.0);
            }
            push(tree, InputKind::Release, 0, c.x, c.y, t, PointerDevice::Mouse, b, 1.0);
            st.held = 0;
            st.at = (c.x, c.y);
            // let go, the pointer is over what it released on: hovering, so a leave
            // straight after is told
            st.hovering = true;
        }
    }
    if inp.valid && (inp.x, inp.y) != st.at {
        if st.held != 0 {
            push(tree, InputKind::Move, 0, inp.x, inp.y, t, PointerDevice::Mouse, st.held, 1.0);
        } else {
            tree.hover(inp.x, inp.y, t);
            st.hovering = true;
        }
        st.at = (inp.x, inp.y);
    }
    inp.right_clicked = false;
    if inp.wheel_x != 0.0 || inp.wheel_y != 0.0 {
        // what the message said was held: Ctrl pressed while another window had the
        // keyboard never reached this one as a key
        if inp.wheel_mods >= 0 {
            tree.set_held_modifiers(inp.wheel_mods);
        }
        tree.wheel(inp.x, inp.y, inp.wheel_x, inp.wheel_y, t);
        inp.wheel_x = 0.0;
        inp.wheel_y = 0.0;
    }
}
