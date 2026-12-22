//! rdil's own title bar, the last resort when neither the compositor nor libdecor draws a
//! frame (decision 10): the title, close, maximise and minimise, a drag to move, the edges
//! to resize, a double click to maximise.

use super::Wayland;
use crate::display::{WinId, now};
use rdil_render::draw::{Corners, DrawList, Flush, Vec2};
use rdil_sys::linux::wayland::*;

const BAR_DP: f32 = 32.0;

#[derive(Default)]
pub(super) struct Csd {
    hover: Option<i32>,
    /// the buttons whose press the bar took: their release is its too
    pressed: u32,
    last_click: Option<f64>,
}

impl Wayland {
    fn csd_window(&self) -> Option<(&crate::display::Window, Id)> {
        let s = self.surf_ref(WinId::MAIN)?;
        (s.csd && !s.win.fullscreen).then_some((&s.win, s.toplevel))
    }

    pub(super) fn csd_height(&self) -> i32 {
        self.csd_window().map_or(0, |(w, _)| (BAR_DP * w.scale + 0.5) as i32)
    }

    /// 0 close, 1 maximise, 2 minimise.
    fn button_at(&self, x: f32, y: f32) -> Option<i32> {
        let h = self.csd_height() as f32;
        let (w, _) = self.csd_window()?;
        if y < 0.0 || y >= h {
            return None;
        }
        let bw = h * 1.3;
        let right = w.fb_w as f32;
        (0..3).find(|&i| x >= right - bw * (i + 1) as f32 && x < right - bw * i as f32)
    }

    /// The xdg_toplevel resize edge under (x, y), 0 for none.
    fn edges(&self, x: f32, y: f32) -> u32 {
        use xdg_toplevel::resize_edge as e;
        let Some((w, _)) = self.csd_window() else { return 0 };
        if w.maximised {
            return 0;
        }
        let m = 6.0 * w.scale;
        let mut edge = e::NONE;
        if y < m {
            edge |= e::TOP;
        }
        if y >= w.fb_h as f32 - m {
            edge |= e::BOTTOM;
        }
        if x < m {
            edge |= e::LEFT;
        }
        if x >= w.fb_w as f32 - m {
            edge |= e::RIGHT;
        }
        edge
    }

    /// The pointer's shape over the bar and the edges; None over the content.
    pub(super) fn csd_cursor(&self) -> Option<&'static str> {
        use xdg_toplevel::resize_edge as e;
        let (w, _) = self.csd_window()?;
        let (x, y) = (w.input.x, w.input.y);
        Some(match self.edges(x, y) {
            e::TOP => "n-resize",
            e::BOTTOM => "s-resize",
            e::LEFT => "w-resize",
            e::RIGHT => "e-resize",
            e::TOP_LEFT => "nw-resize",
            e::TOP_RIGHT => "ne-resize",
            e::BOTTOM_LEFT => "sw-resize",
            e::BOTTOM_RIGHT => "se-resize",
            _ if y < self.csd_height() as f32 => "default",
            _ => return None,
        })
    }

    pub(super) fn csd_motion(&mut self) {
        let Some((w, _)) = self.csd_window() else { return };
        let hover = self.button_at(w.input.x, w.input.y);
        if hover != self.csd.hover {
            self.csd.hover = hover;
            if let Some(s) = self.surf(WinId::MAIN) {
                s.win.wants_frame = true;
            }
        }
    }

    /// A button over the window: true when the bar (or an edge) takes it.
    pub(super) fn csd_button(&mut self, serial: u32, button: u32, down: bool) -> bool {
        const LEFT: u32 = 0x110;
        const RIGHT: u32 = 0x111;
        let Some((w, toplevel)) = self.csd_window() else { return false };
        if toplevel.is_none() {
            return false;
        }
        let (x, y, k, maximised) = (w.input.x, w.input.y, w.scale, w.maximised);
        let bit = 1u32 << (button & 31);
        let edges = self.edges(x, y);
        let in_bar = y >= 0.0 && y < self.csd_height() as f32;
        // the release of a press the bar took, wherever it is let go
        if !down {
            let mine = self.csd.pressed & bit != 0;
            self.csd.pressed &= !bit;
            return mine;
        }
        // a move or resize may end with the compositor keeping the release: each press
        // says afresh whose its release is
        if !in_bar && edges == 0 {
            self.csd.pressed &= !bit;
            return false;
        }
        self.csd.pressed |= bit;
        let seat = self.g.seat;
        if button == LEFT && edges != 0 {
            self.conn.request(toplevel, xdg_toplevel::req::RESIZE, &[Arg::Object(seat), Arg::Uint(serial), Arg::Uint(edges)]);
            return true;
        }
        if button == RIGHT && in_bar {
            self.conn.request(toplevel, xdg_toplevel::req::SHOW_WINDOW_MENU, &[Arg::Object(seat), Arg::Uint(serial), Arg::Int((x / k) as i32), Arg::Int((y / k) as i32)]);
            return true;
        }
        if button != LEFT {
            return in_bar;
        }
        use crate::display::Display;
        match self.button_at(x, y) {
            Some(0) => {
                if let Some(s) = self.surf(WinId::MAIN) {
                    s.win.close_requested = true;
                }
                return true;
            }
            Some(1) => {
                self.set_maximised(WinId::MAIN, !maximised);
                return true;
            }
            Some(2) => {
                self.minimise(WinId::MAIN);
                return true;
            }
            _ => {}
        }
        let t = now();
        if self.csd.last_click.is_some_and(|l| t - l < 0.4) {
            self.csd.last_click = None;
            self.set_maximised(WinId::MAIN, !maximised);
            return true;
        }
        self.csd.last_click = Some(t);
        self.conn.request(toplevel, xdg_toplevel::req::MOVE, &[Arg::Object(seat), Arg::Uint(serial)]);
        true
    }

    pub(super) fn csd_draw(&mut self, dl: &mut DrawList, bg: u32) {
        let height = self.csd_height();
        let Some((win, _)) = self.csd_window() else { return };
        let (h, w, k) = (height as f32, win.fb_w as f32, win.scale);
        // the window colour a shade towards grey; black or white ink by its lightness
        let (r, g, b) = ((bg & 0xFF) as i32, ((bg >> 8) & 0xFF) as i32, ((bg >> 16) & 0xFF) as i32);
        let dark = r * 299 + g * 587 + b * 114 < 128_000;
        let shade = |c: i32| (if dark { c + 14 } else { c - 14 }).clamp(0, 255) as u32;
        let bar = 0xFF00_0000 | (shade(b) << 16) | (shade(g) << 8) | shade(r);
        let ink: u32 = if dark { 0xFFEE_EEEE } else { 0xFF20_2020 };
        let hot: u32 = if dark { 0x30FF_FFFF } else { 0x2000_0000 };
        let v = |x: f32, y: f32| Vec2::new(x, y);
        let square = Corners::all(0.0);
        dl.add_rect_filled(v(0.0, 0.0), v(w, h), bar, square, Flush::default());
        dl.add_rect_filled(v(0.0, h - 1.0), v(w, h), if dark { 0x40FF_FFFF } else { 0x3000_0000 }, square, Flush::default());
        let bw = h * 1.3;
        for i in 0..3 {
            let x0 = w - bw * (i + 1) as f32;
            let (cx, cy, s) = (x0 + bw * 0.5, h * 0.5, h * 0.16);
            let hover = self.csd.hover == Some(i);
            if hover {
                dl.add_rect_filled(v(x0, 0.0), v(x0 + bw, h - 1.0), if i == 0 { 0xFF2B_11C4 } else { hot }, square, Flush::default());
            }
            let c = if hover && i == 0 { 0xFFFF_FFFF } else { ink };
            let t = k.max(1.0);
            match i {
                0 => {
                    dl.add_line(v(cx - s, cy - s), v(cx + s, cy + s), c, t);
                    dl.add_line(v(cx - s, cy + s), v(cx + s, cy - s), c, t);
                }
                1 => dl.add_rect(v(cx - s, cy - s), v(cx + s, cy + s), c, square, t),
                _ => dl.add_line(v(cx - s, cy + s * 0.6), v(cx + s, cy + s * 0.6), c, t),
            }
        }
        let title = self.surf_ref(WinId::MAIN).map(|s| s.title.clone()).unwrap_or_default();
        let px = h * 0.42;
        let mut clip = dl.clip();
        (clip.x0, clip.y0, clip.x1, clip.y1) = (0.0, 0.0, w - bw * 3.0 - h * 0.3, h);
        dl.push_clip(clip, true);
        rdil_render::font::with(|f| {
            let face = f.default_face();
            f.draw_text(dl, face, px, v(h * 0.4, (h - px) * 0.5), ink, title.as_bytes(), 0.0);
        });
        dl.pop_clip();
    }
}
