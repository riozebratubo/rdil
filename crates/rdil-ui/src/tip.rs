//! The attached ToolTip (dil_tip.h / .cpp): `ToolTip.text`, `ToolTip.visible`,
//! `ToolTip.delay` and `ToolTip.timeout`, written on any item.
//!
//! ```text
//! ToolButton {
//!     id: copy
//!     ToolTip.visible: copy.hovered
//!     ToolTip.text: "Copy"
//! }
//! ```
//!
//! There is one tip per window that every item's attached properties point at, and so does
//! DIL: a `ToolTip { shared: true }` in the window (an ApplicationWindow holds one)
//! registers itself here as the host, and an item that writes `ToolTip.visible` asks the
//! host to show its text under the item -- after `ToolTip.delay` -- and to take it away
//! again when the value goes false, the item goes away, or another item's tip is wanted.
//!
//! What an item writes is kept here, by the item ([`TipAttached`]; DIL keeps it in the
//! component and the item points at it). The hosts and what is up are the context's
//! (D31). A host is its control's root item, and what shows and hides its tip are
//! [`Fire`]s for the control's own functions (D59):
//!
//! - show: `(target: Item, text: string, after: real, stay: real)`
//! - hide: `()`
//!
//! An item that goes away says so with [`tip_forget`] (DIL: `~TipAttached`), which the
//! component that wrote its ToolTip.* calls as it is taken apart.

use crate::call::{Call, call};
use crate::cx::Cx;
use crate::input::{Dispatch, Fire};
use crate::item::ItemId;

/// What an item's attached properties say.
#[derive(Clone, Debug, PartialEq)]
pub struct TipAttached {
    pub text: String,
    /// ms; below 0 is the tip's own default
    pub delay: f32,
    /// ms; 0 (a written -1) is until visible goes false
    pub timeout: f32,
    pub visible: bool,
}

impl Default for TipAttached {
    fn default() -> TipAttached {
        TipAttached { text: String::new(), delay: -1.0, timeout: 0.0, visible: false }
    }
}

/// `after` for new words only: the item's ToolTip.text changed while its tip is the one
/// up or waiting. The host takes the words and nothing else -- a tip that timed out or
/// was pressed away stays down, and one that is up keeps its timeout running, as
/// setting the text does.
pub const TIP_WORDS_ONLY: f32 = -2.0;

/// One a window: its shared ToolTip.
#[derive(Clone, Copy, Debug)]
struct Host {
    owner: ItemId,
    /// what the tip was written in: says whose window it is
    at: Option<ItemId>,
    show: Fire,
    hide: Fire,
}

#[derive(Debug, Default)]
pub(crate) struct Tips {
    /// in the order registered: the last is the fallback
    all: Vec<Host>,
    attached: crate::side::ByItem<TipAttached>,
    /// The item whose tip is up, or wanted: what a `visible: false` from any other item
    /// leaves alone; and the host showing it.
    current: Option<ItemId>,
    shown_by: Option<ItemId>,
}

/// The host of the window `it` is in, else the one registered last (a window with no tip
/// of its own: shown as before there was one a window).
fn host_for(cx: &Cx, it: ItemId) -> Option<Host> {
    let all = &cx.tips.all;
    let last = *all.last()?;
    let w = crate::window::window_of(cx, Some(it));
    Some(all.iter().rev().find(|h| crate::window::window_of(cx, h.at) == w).copied().unwrap_or(last))
}

fn host_of(cx: &Cx, owner: Option<ItemId>) -> Option<Host> {
    let owner = owner?;
    cx.tips.all.iter().find(|h| h.owner == owner).copied()
}

/// The tip up now goes down, wherever it is shown.
fn hide_current(cx: &mut Cx, d: Dispatch<'_>) {
    let by = host_of(cx, cx.tips.shown_by);
    cx.tips.current = None;
    cx.tips.shown_by = None;
    if let Some(by) = by {
        call(cx, d, Some(by.hide), Call::new());
    }
}

fn show_for(cx: &mut Cx, d: Dispatch<'_>, it: ItemId, after: f32, stay: f32) {
    let Some(x) = host_for(cx, it) else { return };
    // Moving to another window's item: the first window's tip goes down.
    if cx.tips.shown_by.is_some_and(|by| by != x.owner) {
        hide_current(cx, &mut *d);
    }
    cx.tips.current = Some(it);
    cx.tips.shown_by = Some(x.owner);
    let text = cx.tips.attached.get(&it).map(|t| t.text.clone()).unwrap_or_default();
    call(cx, d, Some(x.show), Call::new().item(Some(it)).text(&text).num(f64::from(after)).num(f64::from(stay)));
}

fn hide_for(cx: &mut Cx, d: Dispatch<'_>, it: ItemId) {
    if cx.tips.current != Some(it) {
        return;
    }
    hide_current(cx, d);
}

fn attached(cx: &mut Cx, it: ItemId) -> &mut TipAttached {
    cx.tips.attached.or_insert_with(it, TipAttached::default)
}

/// Makes `owner` the tip of the window `at` is in (the item the shared ToolTip was
/// written in; None: the app's own window). Every window -- the ApplicationWindow and
/// each Window element -- holds one; an item's tip is shown by the host of its own
/// window, else by the one registered last. Registering again for the same owner
/// replaces its entry; dropping a host leaves the other windows' alone.
pub fn tip_host(cx: &mut Cx, owner: ItemId, at: Option<ItemId>, show: Fire, hide: Fire) {
    // Registered again: the old entry goes. Windows are told apart only when a tip is
    // shown (a Window's own state may not exist yet as its tip is made); then the last
    // registered of a window's hosts is the one used.
    tip_host_drop(cx, owner);
    cx.tips.all.push(Host { owner, at, show, hide });
}

/// The registered hosts' owners, in the order registered (a test that stands its own hosts
/// in drops these first).
pub fn tip_host_owners(cx: &Cx) -> Vec<ItemId> {
    cx.tips.all.iter().map(|h| h.owner).collect()
}

pub fn tip_host_drop(cx: &mut Cx, owner: ItemId) {
    cx.tips.all.retain(|h| h.owner != owner);
    if cx.tips.shown_by == Some(owner) {
        cx.tips.current = None;
        cx.tips.shown_by = None;
    }
}

// ---- what an item's attached properties say, as its bindings write them ----

pub fn tip_text(cx: &mut Cx, d: Dispatch<'_>, it: ItemId, text: &str) {
    let t = attached(cx, it);
    if t.text == text {
        return;
    }
    t.text = text.to_string();
    let visible = t.visible;
    // Said while it is up (or waiting out its delay): the tip reads the new words at
    // once, and only that. It was a fresh showing: a tip that had timed out came back
    // up, and one that was up had its timeout restarted on every change -- a readout's
    // tip never went away (review 2026-11-21d).
    if visible
        && cx.tips.current == Some(it)
        && let Some(x) = host_of(cx, cx.tips.shown_by)
    {
        call(cx, d, Some(x.show), Call::new().item(Some(it)).text(text).num(f64::from(TIP_WORDS_ONLY)).num(0.0));
    }
}

pub fn tip_visible(cx: &mut Cx, d: Dispatch<'_>, it: ItemId, visible: bool) {
    let t = attached(cx, it);
    if t.visible == visible {
        return;
    }
    t.visible = visible;
    let (delay, timeout) = (t.delay, t.timeout);
    if visible {
        show_for(cx, d, it, delay, timeout);
    } else {
        hide_for(cx, d, it);
    }
}

pub fn tip_delay(cx: &mut Cx, it: ItemId, ms: f32) {
    attached(cx, it).delay = ms;
}

pub fn tip_timeout(cx: &mut Cx, it: ItemId, ms: f32) {
    attached(cx, it).timeout = if ms > 0.0 { ms } else { 0.0 };
}

/// ToolTip.show(text, timeout), called from a handler: the shared tip up
/// about `it` now with `text`, for `ms` (below 0: the item's ToolTip.timeout, which left
/// alone is until hidden).
pub fn tip_show(cx: &mut Cx, d: Dispatch<'_>, it: ItemId, text: &str, ms: f32) {
    let t = attached(cx, it);
    t.text = text.to_string();
    t.visible = true;
    let stay = if ms >= 0.0 { ms } else { t.timeout };
    // Now, not after the delay: what was asked for is a showing.
    show_for(cx, d, it, 0.0, stay);
}

/// ...and ToolTip.hide().
pub fn tip_hide(cx: &mut Cx, d: Dispatch<'_>, it: ItemId) {
    attached(cx, it).visible = false;
    hide_for(cx, d, it);
}

/// The item is going away: its tip, if it is the one up, goes down (DIL's ~TipAttached).
pub fn tip_forget(cx: &mut Cx, d: Dispatch<'_>, it: ItemId) {
    if cx.tips.current == Some(it) {
        hide_current(cx, d);
    }
    cx.tips.attached.remove(&it);
}

/// The same, from where there is no dispatcher: a component taken apart (generated
/// `dil_destroy`, as DIL's `~TipAttached` runs from the item's destructor). The host's hide
/// waits on the tree's notes and goes out this frame (D62's way, `flick::deliver_notes`).
pub fn tip_gone(cx: &mut Cx, it: ItemId) {
    if cx.tips.current == Some(it) {
        let by = host_of(cx, cx.tips.shown_by);
        cx.tips.current = None;
        cx.tips.shown_by = None;
        if let Some(by) = by {
            cx.tree.notes.push((by.hide, crate::input::Args::None));
            cx.want_frame_in(0.0);
        }
    }
    cx.tips.attached.remove(&it);
}

/// What an item's attached properties say now: what a read of `ToolTip.text` gives.
pub fn tip_of(cx: &Cx, it: ItemId) -> TipAttached {
    cx.tips.attached.get(&it).cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::CALL_BASE;
    use crate::input::Args;

    fn said(cx: &mut Cx, f: impl FnOnce(&mut Cx, Dispatch<'_>)) -> Vec<String> {
        let mut out = Vec::new();
        f(cx, &mut |_cx, fr, args| {
            if let Args::Call(a) = args {
                out.push(if fr.index == CALL_BASE { format!("show {:?} {} {}", a.text, a.n[0], a.n[1]) } else { "hide".to_string() });
            }
        });
        out
    }

    #[test]
    fn a_tip_goes_up_and_down_with_visible() {
        let mut cx = Cx::manual();
        let host = cx.tree.create(crate::item::Kind::Item(Default::default()));
        let (a, b) = (cx.tree.create(crate::item::Kind::Item(Default::default())), cx.tree.create(crate::item::Kind::Item(Default::default())));
        tip_host(&mut cx, host, None, Fire { owner: 1, index: CALL_BASE }, Fire { owner: 1, index: CALL_BASE + 1 });
        tip_delay(&mut cx, a, 300.0);
        tip_timeout(&mut cx, a, -1.0); // "until hidden"
        assert_eq!(said(&mut cx, |cx, d| tip_text(cx, d, a, "Copy")), Vec::<String>::new());
        assert_eq!(said(&mut cx, |cx, d| tip_visible(cx, d, a, true)), ["show \"Copy\" 300 0"]);
        // new words while it is up: the words only
        assert_eq!(said(&mut cx, |cx, d| tip_text(cx, d, a, "Copied")), ["show \"Copied\" -2 0"]);
        // another item's `visible: false` leaves it alone
        assert_eq!(said(&mut cx, |cx, d| tip_visible(cx, d, b, false)), Vec::<String>::new());
        assert_eq!(said(&mut cx, |cx, d| tip_visible(cx, d, a, false)), ["hide"]);
        // show() from a handler is at once, for the time given
        assert_eq!(said(&mut cx, |cx, d| tip_show(cx, d, b, "Hi", 1500.0)), ["show \"Hi\" 0 1500"]);
        assert!(tip_of(&cx, b).visible);
        // the item goes: its tip with it
        assert_eq!(said(&mut cx, |cx, d| tip_forget(cx, d, b)), ["hide"]);
        // no host: nothing is shown
        tip_host_drop(&mut cx, host);
        assert_eq!(said(&mut cx, |cx, d| tip_visible(cx, d, a, true)), Vec::<String>::new());
    }
}
