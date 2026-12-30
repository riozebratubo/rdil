//! A board with no hardware: the panel's memory kept here, its events and its clock
//! scripted. What the host's own tests run on, and what an app's can -- the device's pixel
//! format, its bands and its ceiling on layers, with nothing to plug in.

use crate::{Board, Display, Event, PixelFormat};
use std::collections::VecDeque;

/// See the module's note. Time moves only when the host waits: by what it asked to wait,
/// or to the next scripted event, whichever is sooner. With nothing scripted left and
/// nothing to wait for, the app is told to end.
#[derive(Debug)]
pub struct MemoryBoard {
    display: Display,
    framebuffer: bool,
    /// what the panel shows, in its own format
    pub panel: Vec<u8>,
    script: VecDeque<(f64, Event)>,
    clock: f64,
    end_at: Option<f64>,
    /// what the device would have needed
    pub frames: u64,
    pub shown: u64,
    pub sent_bytes: u64,
    /// the part of the panel each shown frame changed
    pub changes: Vec<(i32, i32, i32, i32)>,
}

impl MemoryBoard {
    /// A panel of `width` x `height`. `band_rows` 0 is a board with a framebuffer; more,
    /// one that takes its frames that many rows at a time.
    pub fn new(width: i32, height: i32, format: PixelFormat, band_rows: i32) -> MemoryBoard {
        let display = Display { width, height, format, band_rows, ..Display::default() };
        MemoryBoard { display, framebuffer: band_rows <= 0, panel: vec![0u8; width as usize * height as usize * format.bytes()], script: VecDeque::new(), clock: 0.0, end_at: None, frames: 0, shown: 0, sent_bytes: 0, changes: Vec::new() }
    }

    /// `e` at `seconds` on the board's clock. In the order they are to happen.
    pub fn at(mut self, seconds: f64, e: Event) -> MemoryBoard {
        self.script.push_back((seconds, e));
        self
    }

    /// A tap: a press and its release a tenth of a second later.
    pub fn tap(self, seconds: f64, x: f32, y: f32) -> MemoryBoard {
        self.at(seconds, Event::Down { id: 0, x, y }).at(seconds + 0.1, Event::Up { id: 0, x, y })
    }

    /// A mouse moved to (x, y) at `seconds`.
    pub fn mouse(self, seconds: f64, x: f32, y: f32) -> MemoryBoard {
        self.at(seconds, Event::MouseMove { x, y })
    }

    /// The app ends at `seconds`, whatever it still wants to draw.
    pub fn end_at(mut self, seconds: f64) -> MemoryBoard {
        self.end_at = Some(seconds);
        self
    }

    /// The panel mounted turned (Display::rotation): 90, 180 or 270.
    pub fn rotation(mut self, degrees: i32) -> MemoryBoard {
        self.display.rotation = degrees;
        self
    }

    /// How many bytes the layers may take (Display::layer_budget).
    pub fn layer_budget(mut self, bytes: usize) -> MemoryBoard {
        self.display.layer_budget = bytes;
        self
    }

    /// The panel as RGBA, whatever its format: for a picture, or to compare two boards.
    pub fn rgba(&self) -> Vec<u8> {
        let n = self.display.width as usize * self.display.height as usize;
        let mut out = vec![255u8; n * 4];
        for i in 0..n {
            let o = &mut out[i * 4..i * 4 + 4];
            match self.display.format {
                PixelFormat::Rgb565 => {
                    let v = u16::from_le_bytes([self.panel[i * 2], self.panel[i * 2 + 1]]);
                    let (r, g, b) = ((v >> 11) & 31, (v >> 5) & 63, v & 31);
                    o[0] = ((r << 3) | (r >> 2)) as u8;
                    o[1] = ((g << 2) | (g >> 4)) as u8;
                    o[2] = ((b << 3) | (b >> 2)) as u8;
                }
                PixelFormat::Bgrx8888 => {
                    o[0] = self.panel[i * 4 + 2];
                    o[1] = self.panel[i * 4 + 1];
                    o[2] = self.panel[i * 4];
                }
                PixelFormat::Rgba8888 => o.copy_from_slice(&self.panel[i * 4..i * 4 + 4]),
            }
        }
        out
    }
}

impl Board for MemoryBoard {
    fn begin(&mut self) -> Option<Display> {
        Some(self.display)
    }

    fn framebuffer(&mut self) -> Option<(&mut [u8], usize)> {
        if !self.framebuffer {
            return None;
        }
        let stride = self.display.width as usize * self.display.format.bytes();
        Some((&mut self.panel, stride))
    }

    fn flush(&mut self, x: i32, y: i32, w: i32, h: i32, pixels: &[u8]) {
        if x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > self.display.width || y + h > self.display.height {
            return;
        }
        let bpp = self.display.format.bytes();
        let n = w as usize * bpp;
        for row in 0..h as usize {
            let to = ((y as usize + row) * self.display.width as usize + x as usize) * bpp;
            self.panel[to..to + n].copy_from_slice(&pixels[row * n..row * n + n]);
        }
        self.sent_bytes += (n * h as usize) as u64;
    }

    fn frame_end(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.frames += 1;
        if w <= 0 || h <= 0 {
            return;
        }
        self.shown += 1;
        self.changes.push((x, y, w, h));
        if self.framebuffer {
            // what a board that copies the changed part would move
            self.sent_bytes += w as u64 * h as u64 * self.display.format.bytes() as u64;
        }
    }

    fn poll(&mut self) -> Option<Event> {
        if self.end_at.is_some_and(|t| self.clock >= t) {
            self.end_at = None;
            return Some(Event::Quit);
        }
        if self.script.front().is_some_and(|(t, _)| *t <= self.clock) {
            return self.script.pop_front().map(|(_, e)| e);
        }
        None
    }

    fn now(&mut self) -> f64 {
        self.clock
    }

    fn wait(&mut self, seconds: Option<f64>) {
        // to whichever comes first: what the host waits for, the next thing scripted, the end
        let mut until = seconds.map(|s| self.clock + s.max(0.0));
        for t in self.script.front().map(|(t, _)| *t).into_iter().chain(self.end_at) {
            until = Some(until.map_or(t, |u| u.min(t)));
        }
        match until {
            // (a step at least: a wait of nothing would spin where a clock stands still)
            Some(u) => self.clock = u.max(self.clock + 1e-4),
            // nothing to wait for and nothing left to happen: it is over
            None => self.end_at = Some(self.clock),
        }
    }
}
