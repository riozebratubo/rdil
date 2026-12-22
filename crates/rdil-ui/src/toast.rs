//! Toasts (dil_toast.cpp): queued, one on screen at a time, drawn over everything else and
//! faded in and out. Android's system toast's look and times.

use crate::cx::Cx;
use crate::values::{Ctx, Vec2};
use rdil_render::draw::{Corners, DrawList, Flush};
use rdil_render::font::{self, Elide, Layout, Span, Style, Wrap};
use std::collections::VecDeque;

pub const SHORT: i32 = 0; // 2 s
pub const LONG: i32 = 1; // 3.5 s

const SHORT_S: f64 = 2.0;
const LONG_S: f64 = 3.5;
const FADE_IN: f64 = 0.2;
const FADE_OUT: f64 = 0.25;
const SIDE_GAP: f32 = 24.0; // kept clear either side on a narrow screen
const MAX_W: f32 = 400.0;
const MAX_LINES: i32 = 2;

/// How a toast is drawn, in dp; colours 0xAABBGGRR.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub fill: u32,
    pub ink: u32,
    pub text_dp: f32,
    pub radius: f32,
    pub min_h: f32,
    pub pad_h: f32,
    pub pad_v: f32,
    /// above the room's bottom (and the safe area)
    pub bottom: f32,
}

impl Default for Look {
    fn default() -> Look {
        Look { fill: 0xE632_3232, ink: 0xFFFF_FFFF, text_dp: 14.0, radius: 24.0, min_h: 48.0, pad_h: 16.0, pad_v: 12.0, bottom: 24.0 }
    }
}

rdil_core::optional!(Toasts);

/// The style's look. A static, so that an app that shows no toast has none of the theme's
/// part in it (rdil_core::used::Late).
static LOOK: rdil_core::used::Late<fn(&Cx) -> Look> = rdil_core::used::Late::new();

#[derive(Default)]
pub(crate) struct Toasts {
    queue: VecDeque<(String, i32)>,
    /// the one on screen: its text, duration and the frame time it first drew
    showing: Option<(String, i32, f64)>,
}

/// Where the look comes from: a style gives its Theme's, asked at each toast frame, so a
/// dark/light flip shows at once (DIL's set_look_source; here the context's, D60).
pub fn set_look_source(_: &mut Cx, source: fn(&Cx) -> Look) {
    LOOK.set(source);
}

/// The look in force.
pub fn look(cx: &Cx) -> Look {
    LOOK.get().map_or_else(Look::default, |f| f(cx))
}

/// Queues one. An empty text is ignored.
pub fn show(cx: &mut Cx, text: &str, duration: i32) {
    if text.is_empty() {
        return;
    }
    <Toasts as rdil_core::used::Optional>::used().set();
    cx.toasts.queue.push_back((text.to_string(), if duration == LONG { LONG } else { SHORT }));
    cx.tree.want_next_frame();
}

/// Whether one is on screen or waiting.
#[inline(always)]
pub fn pending(cx: &Cx) -> bool {
    if <Toasts as rdil_core::used::Optional>::used().on() { pending_made(cx) } else { false }
}

fn pending_made(cx: &Cx) -> bool {
    cx.toasts.showing.is_some() || !cx.toasts.queue.is_empty()
}

/// Drops the one showing and every one waiting.
#[inline(always)]
pub fn cancel_all(cx: &mut Cx) {
    if <Toasts as rdil_core::used::Optional>::used().on() {
        cancel_all_made(cx)
    }
}

fn cancel_all_made(cx: &mut Cx) {
    cx.toasts = Toasts::default();
    cx.tree.want_next_frame();
}

/// A colour's own alpha times the fade.
fn faded(c: u32, a: f32) -> u32 {
    let k = a.clamp(0.0, 1.0);
    let al = ((c >> 24) as f32 * k + 0.5) as u32;
    (c & 0x00FF_FFFF) | (al << 24)
}

/// Draws the one showing, after everything else is drawn.
#[inline(always)]
pub(crate) fn paint(cx: &mut Cx, c: &Ctx, dl: &mut DrawList) {
    if <Toasts as rdil_core::used::Optional>::used().on() {
        paint_made(cx, c, dl)
    }
}

fn paint_made(cx: &mut Cx, c: &Ctx, dl: &mut DrawList) {
    if cx.toasts.showing.is_none() {
        let Some((text, duration)) = cx.toasts.queue.pop_front() else { return };
        cx.tree.post_announcement(&text);
        cx.toasts.showing = Some((text, duration, c.time));
    }
    let Some((text, duration, started)) = cx.toasts.showing.clone() else { return };
    let dur = if duration == LONG { LONG_S } else { SHORT_S };
    let t = c.time - started;
    if t >= dur + FADE_OUT {
        // gone: the next one, if any, starts in the next frame
        cx.toasts.showing = None;
        cx.tree.want_next_frame();
        return;
    }
    let mut a = 1.0f32;
    if t < FADE_IN {
        a = (t / FADE_IN) as f32;
    } else if t > dur {
        a = 1.0 - ((t - dur) / FADE_OUT) as f32;
    }
    if t < FADE_IN || t > dur {
        cx.tree.want_next_frame();
    } else {
        cx.tree.want_frame_at(started + dur);
    }

    let look = look(cx);
    let k = if c.scale > 0.0 { c.scale } else { 1.0 };
    let sel = font::select(None, font::WEIGHT_NORMAL, false);
    if sel.face.is_none() {
        return;
    }
    let px = look.text_dp * k;
    let st = Style { face: sel.face, px, line_height: font::line_height(sel.face, px), ..Style::default() };
    // an edge-to-edge screen's room runs under the navigation bar: kept above it
    let safe_bottom = if crate::screen::platform::edge_to_edge(cx) { crate::screen::metrics(cx).safe_bottom } else { 0.0 };
    let room = c.bounds;
    let max_w = (room.w - 2.0 * SIDE_GAP * k).min(MAX_W * k);
    let text_w = (max_w - 2.0 * look.pad_h * k).max(1.0);
    let mut lay = Layout::default();
    let one = [Span { from: 0, to: text.len(), ..Span::default() }];
    font::lay_out(&mut lay, &st, text.as_bytes(), &one, text_w, Wrap::Word, MAX_LINES, Elide::Right);

    let w = lay.w + 2.0 * look.pad_h * k;
    let h = (look.min_h * k).max(lay.h + 2.0 * look.pad_v * k);
    let x = room.x + (room.w - w) * 0.5;
    let y = room.y + room.h - (look.bottom + safe_bottom) * k - h;
    let r = (look.radius * k).min(h * 0.5);
    dl.add_rect_filled(Vec2::new(x, y), Vec2::new(x + w, y + h), faded(look.fill, a), Corners::all(r), Flush::default());
    font::draw(dl, &st, &lay, text.as_bytes(), &[], Vec2::new(x + look.pad_h * k, y + (h - lay.h) * 0.5), faded(look.ink, a), 1, lay.w);
}
