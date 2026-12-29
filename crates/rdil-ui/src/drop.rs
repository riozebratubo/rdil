//! Dragging something onto something else (dil_drop.cpp): `Drag` attached property
//! and its DropArea.
//!
//! The rules: a drag starts when `Drag.active` goes true and is only a drop when
//! `Drag.drop()` is called. Letting `active` go false without it cancels, and nothing is
//! dropped.
//!
//! Drags from other apps come in through the host's drop target (`external_drag_*`) and
//! land on a DropArea with no `keys`. `Drag.dragType: Drag.Automatic` drags out to them:
//! the drag is handed to the host at the next frame, and is the platform's from then until
//! the host says it ended.
//!
//! What DIL keeps in process-wide statics is the tree's here (`Tree.drops`). A DropArea is
//! an Item with its state beside it, as a MouseArea is; its work is done in the tick, which
//! calls the screen at once (D29).
//!
//! Not yet: windows (a Window element's own DropAreas; there is one window until R7e).

use crate::Cx;
use crate::input::{Args, Dispatch, Fire, fire};
use crate::container::Container;
use crate::item::{ItemId, Kind, Tree};
use crate::values::{Ctx, Rect, Vec2};
use rdil_core::keys;

/// Drop actions : what a drop does with what it carries.
pub const IGNORE_ACTION: i32 = 0;
pub const COPY_ACTION: i32 = 1;
pub const MOVE_ACTION: i32 = 2;
pub const LINK_ACTION: i32 = 4;

const NOWHERE: Vec2 = Vec2 { x: -1.0e9, y: -1.0e9 };

/// The action a drag allowing `supported` proposes, with the keys `modifiers` held: Ctrl
/// copies, Shift moves, Ctrl+Shift or Alt links; none, `proposed`. One the drag does not
/// allow falls back to the proposed one, then to copy, move, link.
pub fn drag_action_for(supported: i32, proposed: i32, modifiers: i32) -> i32 {
    let ctrl = modifiers & keys::ControlModifier != 0;
    let shift = modifiers & keys::ShiftModifier != 0;
    let alt = modifiers & keys::AltModifier != 0;
    let want = if (ctrl && shift) || alt {
        LINK_ACTION
    } else if ctrl {
        COPY_ACTION
    } else if shift {
        MOVE_ACTION
    } else {
        proposed
    };
    if want & supported != 0 {
        return want;
    }
    if proposed & supported != 0 {
        return proposed;
    }
    [COPY_ACTION, MOVE_ACTION, LINK_ACTION].into_iter().find(|a| a & supported != 0).unwrap_or(IGNORE_ACTION)
}

/// What `Drag.*` puts beside an item.
#[derive(Clone, Debug)]
pub struct DragAttached {
    pub active: bool,
    pub keys: Vec<String>,
    pub hot_x: f32,
    pub hot_y: f32,
    /// Drag.dragType, numbered: Drag.None (0) and Drag.Internal (2) keep the drag in
    /// the app; Drag.Automatic (1) hands it to the platform as it starts.
    pub drag_type: i32,
    pub mime_data: Vec<(String, String)>,
    pub urls: Vec<String>,
    pub supported_actions: i32,
    pub proposed_action: i32,
    /// Drag.onDragFinished(dropAction)
    pub on_drag_finished: Option<Fire>,
    /// Where an Automatic drag is: 0 none, 1 waiting for the next frame to be handed over,
    /// 2 the platform has it.
    out: u8,
}

impl Default for DragAttached {
    fn default() -> DragAttached {
        DragAttached {
            active: false,
            keys: Vec::new(),
            hot_x: 0.0,
            hot_y: 0.0,
            drag_type: 0,
            mime_data: Vec::new(),
            urls: Vec::new(),
            supported_actions: COPY_ACTION | MOVE_ACTION | LINK_ACTION,
            proposed_action: MOVE_ACTION,
            on_drag_finished: None,
            out: 0,
        }
    }
}

/// Somewhere a dragged thing can be let go of.
#[derive(Clone, Debug)]
pub struct DropArea {
    /// What it takes. Empty means anything.
    pub accept_keys: Vec<String>,
    /// The drag over it, as DragEvent has it in a handler: the action it is taken
    /// with, and `accepted`, true until a handler says otherwise.
    pub drop_action: i32,
    pub drop_accepted: bool,
    /// `preferredAction`: what this area would do with a drag from outside the app when no
    /// key is held -- a drag that proposes nothing of its own, so that a copy is proposed.
    /// Set (a file manager's folder: MOVE_ACTION for files of the same volume), it is what is
    /// proposed here, and Ctrl and Shift still say otherwise. It may change while the drag is
    /// over the area (the handlers hear the new proposal). 0: none, a copy.
    pub preferred_action: i32,
    // x, y: where the drag is, in dp from the area's corner (Args::Drag)
    pub on_entered: Option<Fire>,
    pub on_exited: Option<Fire>,
    pub on_position_changed: Option<Fire>,
    pub on_dropped: Option<Fire>,
    /// Another app's drop: files as local paths (Args::Files), or text (Args::Text).
    pub on_dropped_files: Option<Fire>,
    pub on_dropped_text: Option<Fire>,
    contains_drag: bool,
    refused: bool,
    supported: i32,
    proposed: i32,
    last_proposed: i32,
    last_x: f32,
    last_y: f32,
    /// px per dp, as its last tick had it: a drop lands outside one
    scale: f32,
}

impl Default for DropArea {
    fn default() -> DropArea {
        DropArea {
            accept_keys: Vec::new(),
            drop_action: COPY_ACTION,
            drop_accepted: true,
            preferred_action: IGNORE_ACTION,
            on_entered: None,
            on_exited: None,
            on_position_changed: None,
            on_dropped: None,
            on_dropped_files: None,
            on_dropped_text: None,
            contains_drag: false,
            refused: false,
            supported: COPY_ACTION | MOVE_ACTION | LINK_ACTION,
            proposed: COPY_ACTION,
            last_proposed: -1,
            last_x: 0.0,
            last_y: 0.0,
            scale: 1.0,
        }
    }
}

impl DropArea {
    pub fn contains_drag(&self) -> bool {
        self.contains_drag
    }
    /// It refused the drag over it as it entered: passed over until the drag leaves it.
    pub fn refused(&self) -> bool {
        self.refused
    }
    pub fn supported_actions(&self) -> i32 {
        self.supported
    }
    pub fn proposed_action(&self) -> i32 {
        self.proposed
    }
    pub fn accept_action(&mut self, action: i32) {
        self.drop_action = action;
        self.drop_accepted = true;
    }
    pub fn accept_proposed(&mut self) {
        self.accept_action(self.proposed);
    }
    /// Asked as the drag enters or moves, or lands.
    fn offer(&mut self, supported: i32, proposed: i32) {
        self.supported = supported;
        self.proposed = proposed;
        self.drop_action = proposed;
        self.drop_accepted = proposed != IGNORE_ACTION;
    }
    /// The area's verdict, the handler having run.
    pub fn verdict(&self) -> i32 {
        if self.drop_accepted && self.drop_action & self.supported != 0 { self.drop_action } else { IGNORE_ACTION }
    }
}

/// An Automatic drag, as the host is handed it.
#[derive(Clone, Debug, Default)]
pub struct DragOut {
    pub data: Vec<(String, String)>,
    pub urls: Vec<String>,
    pub supported: i32,
    /// the item dragged: its window is where the drag starts
    pub item: Option<ItemId>,
}

/// Takes an Automatic drag out to the platform; false when it cannot. It says how the
/// drag went with `Tree::drag_out_over` and `Tree::drag_out_ended_action`.
pub type DragOutHost = fn(&mut Tree, &DragOut) -> bool;

/// What native code that began a drag out ([`Tree::start_drag_out`]) is told at its end: the
/// action it was taken with.
struct OutEnded(Box<dyn FnOnce(i32)>);

impl std::fmt::Debug for OutEnded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OutEnded")
    }
}

/// Another app's drag: where it is, and a drop waiting for the next tick.
#[derive(Clone, Debug)]
struct External {
    active: bool,
    at: Vec2,
    dropping: bool,
    drop_at: Vec2,
    /// the drop is our own Automatic drag's
    drop_ours: bool,
    /// ...and what it carried
    drop_keys: Vec<String>,
    files: Vec<String>,
    text: String,
    // What the drag allows and which keys are held (the drop target's word), and the
    // action the area under it would take.
    supported: i32,
    modifiers: i32,
    action: i32,
    /// ...as they were when it was let go
    drop_supported: i32,
    drop_proposed: i32,
    /// its files, where the host reads them before the drop
    carried: Vec<String>,
    /// the window it is over, by its root (None: the app's own), as the drop target says;
    /// and the one it was let go over
    window: Option<ItemId>,
    drop_window: Option<ItemId>,
}

impl Default for External {
    fn default() -> External {
        External {
            active: false,
            at: NOWHERE,
            dropping: false,
            drop_at: Vec2::default(),
            drop_ours: false,
            drop_keys: Vec::new(),
            files: Vec::new(),
            text: String::new(),
            supported: COPY_ACTION | MOVE_ACTION | LINK_ACTION,
            modifiers: 0,
            action: IGNORE_ACTION,
            drop_supported: 0,
            drop_proposed: IGNORE_ACTION,
            carried: Vec::new(),
            window: None,
            drop_window: None,
        }
    }
}

/// An Automatic drag out of the app: the one there can be.
#[derive(Clone, Debug, Default)]
struct Out {
    item: Option<ItemId>,
    /// the MIME types it carries: its keys over our own windows
    keys: Vec<String>,
}

/// A `Drag.*` or a DropArea in the app: with neither, nothing can be dragged or dropped.
#[derive(Debug)]
pub struct Dragged;
rdil_core::optional!(Dragged);

/// How a host gives its own way out of the window for a drag (an app with no `Drag.*` then
/// has none of it); [`Tree::set_drag_out_host`] gives one tree's.
pub static OUT_HOST: rdil_core::used::Late<DragOutHost> = rdil_core::used::Late::new();

/// Whether the app has either.
#[inline(always)]
pub fn used() -> bool {
    <Dragged as rdil_core::used::Optional>::used().on()
}

/// The tree's drag and drop.
#[derive(Default)]
#[derive(Debug)]
pub(crate) struct DropState {
    /// The one drag in progress. There is only ever one.
    source: Option<ItemId>,
    /// A drop asked for but not yet landed: it waits for the tick, so that it lands where
    /// the screen shows the thing, not where it was when the frame began.
    drop_item: Option<ItemId>,
    attached: crate::side::ByItem<DragAttached>,
    /// Every DropArea, in the order they were made -- for a screen written top to bottom
    /// the order they are painted in, so the last one that contains the drag is on top.
    areas: Vec<(ItemId, DropArea)>,
    ext: External,
    out: Out,
    out_host: Option<DragOutHost>,
    out_ended: Option<OutEnded>,
}

fn keys_match(wanted: &[String], carried: &[String]) -> bool {
    // a DropArea that named no keys takes anything
    wanted.is_empty() || wanted.iter().any(|w| carried.contains(w))
}

/// `s` from `from` on, each %XX of two hex digits made the byte it names. A '%' not
/// followed by two hex digits stays as it is.
fn percent_decoded(s: &str, from: usize) -> String {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let mut out = Vec::with_capacity(b.len().saturating_sub(from));
    let mut i = from;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Tree {
    /// A DropArea: an Item, .
    pub fn create_drop_area(&mut self, area: DropArea) -> ItemId {
        let it = self.create(Kind::Item(Container::default()));
        <Dragged as rdil_core::used::Optional>::used().set();
        self.drops.areas.push((it, area));
        it
    }

    #[inline(always)]
    pub fn drop_area(&self, id: ItemId) -> Option<&DropArea> {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.drop_area_made(id) } else { None }
    }

    fn drop_area_made(&self, id: ItemId) -> Option<&DropArea> {
        self.drops.areas.iter().find(|(it, _)| *it == id).map(|(_, a)| a)
    }

    #[inline(always)]
    pub fn drop_area_mut(&mut self, id: ItemId) -> Option<&mut DropArea> {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.drop_area_mut_made(id) } else { None }
    }

    fn drop_area_mut_made(&mut self, id: ItemId) -> Option<&mut DropArea> {
        self.drops.areas.iter_mut().find(|(it, _)| *it == id).map(|(_, a)| a)
    }

    #[inline(always)]
    pub(crate) fn is_drop_area(&self, id: ItemId) -> bool {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.is_drop_area_made(id) } else { false }
    }

    fn is_drop_area_made(&self, id: ItemId) -> bool {
        !self.drops.areas.is_empty() && self.drop_area(id).is_some()
    }

    /// `Drag.*` on an item, made when first written.
    pub fn drag_attached(&mut self, id: ItemId) -> &mut DragAttached {
        <Dragged as rdil_core::used::Optional>::used().set();
        self.drops.attached.or_insert_with(id, DragAttached::default)
    }

    #[inline(always)]
    pub fn drag_attached_of(&self, id: ItemId) -> Option<&DragAttached> {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.drag_attached_of_made(id) } else { None }
    }

    fn drag_attached_of_made(&self, id: ItemId) -> Option<&DragAttached> {
        self.drops.attached.get(&id)
    }

    #[inline(always)]
    pub fn drag_attached_active(&self, id: ItemId) -> bool {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.drag_attached_active_made(id) } else { false }
    }

    fn drag_attached_active_made(&self, id: ItemId) -> bool {
        self.drops.attached.get(&id).is_some_and(|d| d.active)
    }

    /// An item going away while it is dragged, or waiting to land: the drag is over.
    /// Nothing is dropped; the DropArea it was over hears it leave at its next tick.
    #[inline(always)]
    pub(crate) fn drop_forget(&mut self, id: ItemId) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.drop_forget_made(id)
        }
    }

    fn drop_forget_made(&mut self, id: ItemId) {
        let s = &mut self.drops;
        if s.areas.is_empty() && s.attached.is_empty() {
            return;
        }
        s.areas.retain(|(it, _)| *it != id);
        s.attached.remove(&id);
        if s.drop_item == Some(id) {
            s.drop_item = None;
        }
        if s.source == Some(id) {
            s.source = None;
        }
        if s.out.item == Some(id) {
            s.out = Out::default();
        }
    }

    fn drag_of_source(&self) -> Option<&DragAttached> {
        self.drops.attached.get(&self.drops.source?)
    }

    /// Whether an Automatic drag of ours is the platform's now.
    fn out_active(&self) -> bool {
        self.drops.out.item.and_then(|it| self.drops.attached.get(&it)).is_some_and(|d| d.out == 2)
    }

    #[inline(always)]
    pub fn drag_active(&self) -> bool {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.drag_active_made() } else { false }
    }

    fn drag_active_made(&self) -> bool {
        self.drops.source.is_some()
    }

    #[inline(always)]
    pub fn drag_source(&self) -> Option<ItemId> {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.drag_source_made() } else { None }
    }

    fn drag_source_made(&self) -> Option<ItemId> {
        self.drops.source
    }

    /// Where a dragged item is held: its own corner plus its hot spot, in screen px --
    /// where that point is drawn, when something scales or turns the item.
    fn held_at(&self, it: ItemId, d: &DragAttached) -> Vec2 {
        let f = self.frame(it);
        let at = self.drawn(it, Rect { x: f.x + d.hot_x, y: f.y + d.hot_y, w: 0.0, h: 0.0 });
        Vec2 { x: at.x, y: at.y }
    }

    /// The source's corner plus its hot spot, screen px.
    pub fn drag_position(&self) -> Vec2 {
        let (Some(src), Some(d)) = (self.drops.source, self.drag_of_source()) else { return NOWHERE };
        // The platform's: where it is over one of our windows, as the drop target says,
        // and nowhere while it is over someone else's.
        if d.out == 2 {
            return if self.drops.ext.active { self.drops.ext.at } else { NOWHERE };
        }
        self.held_at(src, d)
    }

    pub fn drag_keys(&self) -> &[String] {
        match self.drag_of_source() {
            Some(d) if d.out == 2 => &self.drops.out.keys,
            Some(d) => &d.keys,
            None => &[],
        }
    }

    /// Whether a point of the screen is on `a` as it shows: on it where it is drawn, and
    /// inside everything that clips it. The areas are looked through as a list, not found
    /// by going down the tree as a press is, so nothing else cut them.
    fn shows_at(&self, a: ItemId, at: Vec2) -> bool {
        if !self.frame(a).contains(self.to_local(a, at)) {
            return false;
        }
        let mut up = self.get(a).and_then(|n| n.parent);
        while let Some(it) = up {
            if self.clips(it) && !self.frame(it).contains(self.to_local(it, at)) {
                return false;
            }
            up = self.get(it).and_then(|n| n.parent);
        }
        true
    }

    /// The topmost DropArea under `at` that takes these keys. Another app's drag carries
    /// no keys and is taken only where none are asked for. One that refused this drag as
    /// it entered is passed over, a refused DragEnter goes to what is beneath.
    /// Whether the area `it` is shown in the window whose root is `window` (None: the app's
    /// own). With no Window element there is one window, and every area is in it.
    fn in_window(&self, it: ItemId, window: Option<ItemId>) -> bool {
        if self.window_roots.is_empty() {
            return true;
        }
        let mut top = it;
        while let Some(p) = self.get(top).and_then(|n| n.parent) {
            top = p;
        }
        match window {
            Some(r) => top == r,
            None => !self.window_roots.contains(&top),
        }
    }

    fn area_under(&self, at: Vec2, keys: &[String], external: bool) -> Option<ItemId> {
        self.area_under_in(at, keys, external, self.drops.ext.window)
    }

    /// The window `it` is shown in, by its root (None: the app's own).
    fn window_root_of(&self, it: ItemId) -> Option<ItemId> {
        let mut top = it;
        while let Some(p) = self.get(top).and_then(|n| n.parent) {
            top = p;
        }
        self.window_roots.contains(&top).then_some(top)
    }

    fn area_under_in(&self, at: Vec2, keys: &[String], external: bool, window: Option<ItemId>) -> Option<ItemId> {
        self.drops.areas.iter().rev().find_map(|(it, a)| {
            // effective_visible, not its own flag: inside a hidden item it keeps `visible`
            // and the frame it last had
            let takes = !a.refused
                && self.effective_visible(*it)
                && self.effective_enabled(*it)
                && self.shows_at(*it, at)
                && self.in_window(*it, window)
                && if external { a.accept_keys.is_empty() } else { keys_match(&a.accept_keys, keys) };
            takes.then_some(*it)
        })
    }

    /// What the drag in progress allows, and the action it proposes with the keys held:
    /// another app's (`outside`) by what its drop target says, ours out on the platform by
    /// the keys the drop target says are held, ours in the app by the keys the app has seen.
    fn current_actions(&self, outside: bool) -> (i32, i32) {
        if outside {
            let supported = self.drops.ext.supported;
            (supported, drag_action_for(supported, COPY_ACTION, self.drops.ext.modifiers))
        } else if let Some(d) = self.drag_of_source() {
            let mods = if d.out == 2 { self.drops.ext.modifiers } else { self.held_modifiers() };
            (d.supported_actions, drag_action_for(d.supported_actions, d.proposed_action, mods))
        } else {
            (0, IGNORE_ACTION)
        }
    }

    /// The action `a` takes the drag with: its verdict once it has heard the drag, the
    /// proposed one before.
    fn action_of(&self, a: ItemId, outside: bool) -> i32 {
        let (supported, proposed) = self.current_actions(outside);
        match self.drop_area(a) {
            Some(a) if a.contains_drag => a.verdict(),
            Some(a) => self.proposed_to(a, outside, supported, proposed),
            None => proposed,
        }
    }

    /// What is proposed to the area `a`: its own preference for a drag from outside, by the
    /// keys held; else what the drag proposes.
    fn proposed_to(&self, a: &DropArea, outside: bool, supported: i32, proposed: i32) -> i32 {
        if outside && a.preferred_action != IGNORE_ACTION {
            drag_action_for(supported, a.preferred_action, self.drops.ext.modifiers)
        } else {
            proposed
        }
    }

    /// What `Drag.active: true` compiles to. Writing it false without a drop is the
    /// cancel: every DropArea hears that the drag has left.
    pub fn drag_set_active(&mut self, it: ItemId, on: bool) {
        let d = self.drag_attached(it);
        // the platform's until it says it ended
        if d.out == 2 {
            return;
        }
        let waiting = !on && d.out == 1;
        if waiting {
            d.out = 0; // let go before it was handed over: it never leaves
        }
        d.active = on;
        let automatic = d.drag_type == 1 && d.out == 0;
        if waiting {
            self.drops.out = Out::default();
        }
        if on {
            self.drops.source = Some(it);
            // Handed to the host at the top of the next frame: from here, inside a handler
            // or a binding, a host whose drag loop is modal would run it inside the frame.
            if automatic {
                if let Some(old) = self.drops.out.item.filter(|&o| o != it)
                    && let Some(o) = self.drops.attached.get_mut(&old)
                {
                    o.out = 0;
                }
                let d = self.drag_attached(it);
                d.out = 1;
                let mut keys: Vec<String> = d.mime_data.iter().map(|kv| kv.0.clone()).collect();
                if !d.urls.is_empty() {
                    keys.push("text/uri-list".to_string());
                }
                self.drops.out = Out { item: Some(it), keys };
                self.want_next_frame();
            }
            return;
        }
        if self.drops.source == Some(it) {
            self.drops.source = None;
        }
    }

    pub fn drag_drop(&mut self, it: ItemId) {
        let d = self.drag_attached(it);
        // An Automatic drag is dropped where the platform's pointer lets go, not here; one
        // not yet handed over ends as a drop would, inside the app.
        if d.out == 2 {
            return;
        }
        let waiting = d.out == 1;
        d.out = 0;
        // Dropping names the item being dropped, so it does not matter whether the binding
        // that sets `Drag.active` has been recomputed yet.
        d.active = false;
        if waiting {
            self.drops.out = Out::default();
        }
        self.drops.drop_item = Some(it);
        if self.drops.source == Some(it) {
            self.drops.source = None;
        }
    }

    pub fn drag_cancel(&mut self, it: ItemId) {
        if self.drag_attached(it).out == 2 {
            return; // the platform's to cancel: Escape, or letting go over nothing
        }
        if self.drops.drop_item == Some(it) {
            self.drops.drop_item = None;
        }
        self.drag_set_active(it, false);
    }

    // ---- an Automatic drag out of the app ----

    pub fn set_drag_out_host(&mut self, host: Option<DragOutHost>) {
        self.drops.out_host = host;
    }

    /// The frame after `Drag.active` went true on an Automatic drag: handed to the host,
    /// from the top of a frame and before anything of it has run. A host that cannot take
    /// it leaves it in the app, as Drag.Internal's.
    #[inline(always)]
    pub(crate) fn drag_frame_start(&mut self) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.drag_frame_start_made()
        }
    }

    fn drag_frame_start_made(&mut self) {
        let Some(it) = self.drops.out.item else { return };
        let Some(d) = self.drops.attached.get_mut(&it).filter(|d| d.out == 1) else { return };
        d.out = 2;
        let out = DragOut { data: d.mime_data.clone(), urls: d.urls.clone(), supported: d.supported_actions, item: Some(it) };
        let host = self.drops.out_host.or_else(|| OUT_HOST.get());
        if !host.is_some_and(|h| h(self, &out)) {
            // in the app, then
            if let Some(d) = self.drops.attached.get_mut(&it) {
                d.out = 0;
            }
            self.drops.out = Out::default();
        }
    }

    /// A drag out begun by native code, of nothing in the tree (a list's rows, as files): from
    /// a press that is still held, at once. `ended` is told the action it was taken with
    /// (Dil.IgnoreAction: nothing took it), once. False, and `ended` never called: the platform
    /// cannot take it, or one is under way.
    pub fn start_drag_out(&mut self, out: &DragOut, ended: impl FnOnce(i32) + 'static) -> bool {
        <Dragged as rdil_core::used::Optional>::used().set();
        if self.drops.out_ended.is_some() || self.drops.out.item.is_some() {
            return false;
        }
        let host = self.drops.out_host.or_else(|| OUT_HOST.get());
        let begun = host.is_some_and(|h| h(self, out));
        if begun {
            self.drops.out_ended = Some(OutEnded(Box::new(ended)));
        }
        begun
    }

    /// The platform said our Automatic drag is over, with the action it was taken with:
    /// the element is not dragged, and hears how it ended (at the next frame's routing).
    #[inline(always)]
    pub fn drag_out_ended_action(&mut self, action: i32) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.drag_out_ended_action_made(action)
        }
    }

    fn drag_out_ended_action_made(&mut self, action: i32) {
        let item = self.drops.out.item;
        if let Some(d) = item.and_then(|it| self.drops.attached.get_mut(&it)) {
            d.out = 0;
            d.active = false;
            let f = d.on_drag_finished;
            self.fire_later(f, Args::Action(action));
        }
        if self.drops.source == item {
            self.drops.source = None;
        }
        self.drops.out = Out::default();
        let ended = self.drops.out_ended.take();
        self.drops.ext.active = false;
        self.drops.ext.at = NOWHERE;
        if !self.drops.ext.dropping {
            self.set_drag_modifiers(None);
        }
        self.want_next_frame();
        if let Some(OutEnded(told)) = ended {
            told(action);
        }
    }

    /// A host that says only whether it was dropped: a copy, then.
    #[inline(always)]
    pub fn drag_out_ended(&mut self, dropped: bool) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.drag_out_ended_made(dropped)
        }
    }

    fn drag_out_ended_made(&mut self, dropped: bool) {
        self.drag_out_ended_action(if dropped { COPY_ACTION } else { IGNORE_ACTION });
    }

    /// The host's word that our drag is over our own window, as a drop target would say
    /// it: 1 over it at `at`, 2 left, 3 let go.
    #[inline(always)]
    pub fn drag_out_over(&mut self, what: i32, at: Vec2) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.drag_out_over_made(what, at)
        }
    }

    fn drag_out_over_made(&mut self, what: i32, at: Vec2) {
        match what {
            1 if !self.drops.ext.active => self.external_drag_enter(at),
            1 => self.external_drag_move(at),
            2 => self.external_drag_leave(),
            3 => {
                self.external_drag_drop(at, &[], "");
            }
            _ => {}
        }
    }

    /// What a drag that came from us carries, as another app sees it: its files (file:
    /// URLs as paths) and its text.
    fn out_payload(d: &DragAttached) -> (Vec<String>, String) {
        let mut files = Vec::new();
        for u in &d.urls {
            if u.starts_with("file://") {
                let p = percent_decoded(u, 7);
                // file://host/path: the host goes
                let mut p = match p.find('/') {
                    Some(slash) => p[slash..].to_string(),
                    None => p,
                };
                if cfg!(windows) && p.len() > 2 && p.as_bytes()[0] == b'/' && p.as_bytes()[2] == b':' {
                    p.remove(0); // file:///C:/x is C:/x
                }
                files.push(p);
            }
        }
        let text = match d.mime_data.iter().find(|kv| kv.0 == "text/plain") {
            Some(t) => t.1.clone(),
            None if !d.urls.is_empty() && files.is_empty() => d.urls[0].clone(),
            None => String::new(),
        };
        (files, text)
    }

    // ---- another app's drag ----

    /// The drag is over the window whose root is `window` (None: the app's own) from now
    /// on: what the drop target of that window says.
    #[inline(always)]
    pub fn external_drag_in(&mut self, window: Option<ItemId>) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.external_drag_in_made(window)
        }
    }

    fn external_drag_in_made(&mut self, window: Option<ItemId>) {
        if self.drops.ext.window != window {
            self.drops.ext.window = window;
            self.want_next_frame();
        }
    }

    #[inline(always)]
    pub fn external_drag_enter(&mut self, at: Vec2) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.external_drag_enter_made(at)
        }
    }

    fn external_drag_enter_made(&mut self, at: Vec2) {
        self.drops.ext.active = true;
        self.drops.ext.at = at;
        self.want_next_frame();
    }

    #[inline(always)]
    pub fn external_drag_move(&mut self, at: Vec2) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.external_drag_move_made(at)
        }
    }

    fn external_drag_move_made(&mut self, at: Vec2) {
        if self.drops.ext.at != at {
            self.want_next_frame();
        }
        self.drops.ext.at = at;
    }

    #[inline(always)]
    pub fn external_drag_leave(&mut self) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.external_drag_leave_made()
        }
    }

    fn external_drag_leave_made(&mut self) {
        self.drops.ext.active = false;
        self.drops.ext.at = NOWHERE;
        self.drops.ext.carried.clear();
        self.set_drag_modifiers(None);
        self.want_next_frame();
    }

    /// The files another app's drag carries, for a host that can read them before the drop
    /// (Wayland): told once it is over a window, forgotten as it leaves or lands.
    #[inline(always)]
    pub fn external_drag_carries(&mut self, files: Vec<String>) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.drops.ext.carried = files;
        }
    }

    /// What lets an app say, while the drag is still over it, what a drop would do -- a file
    /// manager moves within a volume and copies across -- so the pointer and the other app are
    /// told the truth. Empty where the host cannot tell, and for a drag of text. For an
    /// Automatic drag of the app's own out on the platform: its own files.
    #[inline(always)]
    pub fn external_drag_files(&self) -> Vec<String> {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.external_drag_files_made() } else { Vec::new() }
    }

    fn external_drag_files_made(&self) -> Vec<String> {
        match self.drops.out.item.and_then(|it| self.drops.attached.get(&it)).filter(|d| d.out == 2) {
            Some(d) => Tree::out_payload(d).0,
            None => self.drops.ext.carried.clone(),
        }
    }

    /// Whether a DropArea would take it at `at`, for the host's cursor.
    #[inline(always)]
    pub fn external_drag_over(&mut self, at: Vec2) -> bool {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.external_drag_over_made(at) } else { false }
    }

    fn external_drag_over_made(&mut self, at: Vec2) -> bool {
        let ours = self.out_active();
        let a = if ours { self.area_under(at, &self.drops.out.keys, false) } else { self.area_under(at, &[], true) };
        self.drops.ext.action = a.map_or(IGNORE_ACTION, |a| self.action_of(a, !ours));
        self.drops.ext.action != IGNORE_ACTION
    }

    #[inline(always)]
    pub fn external_drag_active(&self) -> bool {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.external_drag_active_made() } else { false }
    }

    fn external_drag_active_made(&self) -> bool {
        self.drops.ext.active
    }

    /// Another app's drag (or ours out on the platform): what it allows and which keys are
    /// held, as the host's drop target hears them -- set before the call they go with.
    #[inline(always)]
    pub fn external_drag_actions(&mut self, supported: i32, modifiers: i32) {
        if <Dragged as rdil_core::used::Optional>::used().on() {
            self.external_drag_actions_made(supported, modifiers)
        }
    }

    fn external_drag_actions_made(&mut self, supported: i32, modifiers: i32) {
        if self.drops.ext.supported != supported || self.drops.ext.modifiers != modifiers {
            self.want_next_frame(); // the areas hear the new proposal at their next tick
        }
        self.drops.ext.supported = supported;
        self.drops.ext.modifiers = modifiers;
        self.set_drag_modifiers(Some(modifiers));
    }

    #[inline(always)]
    pub fn external_drag_action(&self) -> i32 {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.external_drag_action_made() } else { Default::default() }
    }

    fn external_drag_action_made(&self) -> i32 {
        self.drops.ext.action
    }

    /// The drop lands at the next tick, as Drag.drop() does; whether anything was there to
    /// take it.
    #[inline(always)]
    pub fn external_drag_drop(&mut self, at: Vec2, files: &[String], text: &str) -> bool {
        if <Dragged as rdil_core::used::Optional>::used().on() { self.external_drag_drop_made(at, files, text) } else { false }
    }

    fn external_drag_drop_made(&mut self, at: Vec2, files: &[String], text: &str) -> bool {
        self.drops.ext.active = false;
        self.drops.ext.at = NOWHERE;
        self.want_next_frame();
        // Our own Automatic drag let go over one of our windows: it lands as ours, with
        // what it carries as files and text, whatever the platform made of it.
        let ours = self.out_active();
        let keys = if ours { self.drops.out.keys.clone() } else { Vec::new() };
        let onto = self.area_under(at, &keys, !ours);
        let action = onto.map_or(IGNORE_ACTION, |a| self.action_of(a, !ours));
        self.drops.ext.action = action;
        if action == IGNORE_ACTION {
            self.drops.ext.carried.clear();
            self.set_drag_modifiers(None);
            return false;
        }
        let (supported, proposed) = self.current_actions(!ours);
        let (files, text) = match self.drops.out.item.and_then(|it| self.drops.attached.get(&it)).filter(|_| ours) {
            Some(d) => Tree::out_payload(d),
            None => (files.to_vec(), text.to_string()),
        };
        let e = &mut self.drops.ext;
        e.drop_window = e.window;
        (e.drop_supported, e.drop_proposed) = (supported, proposed);
        (e.dropping, e.drop_at, e.drop_ours, e.drop_keys) = (true, at, ours, keys);
        (e.files, e.text) = (files, text);
        true
    }
}

fn drag_finished(cx: &mut Cx, d: Dispatch<'_>, it: ItemId, action: i32) {
    let f = cx.tree.drops.attached.get(&it).and_then(|a| a.on_drag_finished);
    fire(cx, d, f, Args::Action(action));
}

/// Where `at` is in the area, dp from its corner.
fn in_area(cx: &Cx, id: ItemId, at: Vec2) -> (f32, f32) {
    let (l, f) = (cx.tree.to_local(id, at), cx.tree.frame(id));
    let scale = cx.tree.drop_area(id).map_or(1.0, |a| a.scale);
    ((l.x - f.x) / scale, (l.y - f.y) / scale)
}

/// Called on the area the drag ended over, with what the drag allows and proposes; the
/// action it was taken with (IGNORE_ACTION: refused).
fn take_drop(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, at: Vec2, supported: i32, proposed: i32) -> i32 {
    let Some(a) = cx.tree.drop_area_mut(id) else { return IGNORE_ACTION };
    (a.contains_drag, a.refused, a.last_proposed) = (false, false, -1);
    a.offer(supported, proposed);
    let f = a.on_dropped;
    let (x, y) = in_area(cx, id, at);
    fire(cx, d, f, Args::Drag { x, y });
    cx.tree.drop_area(id).map_or(IGNORE_ACTION, |a| a.verdict())
}

fn take_external_drop(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, at: Vec2, files: Vec<String>, text: String, supported: i32, proposed: i32) -> i32 {
    // refused by onDropped (drop.accepted = false): nothing is taken
    let action = take_drop(cx, d, id, at, supported, proposed);
    if action == IGNORE_ACTION {
        return action;
    }
    if !files.is_empty() {
        let f = cx.tree.drop_area(id).and_then(|a| a.on_dropped_files);
        fire(cx, d, f, Args::Files(files));
    }
    if !text.is_empty() {
        let f = cx.tree.drop_area(id).and_then(|a| a.on_dropped_text);
        fire(cx, d, f, Args::Text(text));
    }
    action
}

/// Lands a drop that was asked for earlier in the frame, now that the layout has put the
/// dragged thing where the screen shows it. Called by the first DropArea to tick; with no
/// DropArea in the tree there is nothing to land on anyway.
fn drag_land(cx: &mut Cx, d: Dispatch<'_>) {
    let Some(it) = cx.tree.drops.drop_item.take() else { return };
    let Some(drag) = cx.tree.drops.attached.get(&it).cloned() else { return };
    let at = cx.tree.held_at(it, &drag);
    // in the window the dragged thing is shown in: coordinates are each window's own
    let window = cx.tree.window_root_of(it);
    let action = match cx.tree.area_under_in(at, &drag.keys, false, window) {
        Some(onto) => {
            let proposed = drag_action_for(drag.supported_actions, drag.proposed_action, cx.tree.held_modifiers());
            take_drop(cx, d, onto, at, drag.supported_actions, proposed)
        }
        None => IGNORE_ACTION,
    };
    drag_finished(cx, d, it, action);
}

/// The external drop, landed by the first DropArea to tick, as drag_land() is.
fn external_land(cx: &mut Cx, d: Dispatch<'_>) {
    let e = &mut cx.tree.drops.ext;
    if !e.dropping {
        return;
    }
    e.dropping = false;
    let (files, text) = (std::mem::take(&mut e.files), std::mem::take(&mut e.text));
    let (at, ours, supported, proposed) = (e.drop_at, e.drop_ours, e.drop_supported, e.drop_proposed);
    let (keys, window) = (e.drop_keys.clone(), e.drop_window);
    if let Some(onto) = cx.tree.area_under_in(at, &keys, !ours, window) {
        let proposed = cx.tree.drop_area(onto).map_or(proposed, |a| cx.tree.proposed_to(a, !ours, supported, proposed));
        take_external_drop(cx, d, onto, at, files, text, supported, proposed);
    }
    // The drop target's word on the keys held till here: what took the drop asked.
    cx.tree.set_drag_modifiers(None);
    cx.tree.drops.ext.carried.clear();
}

/// Whether the drag is over it is worked out once a frame, with everything else that moves
/// on its own. `containsDrag` is polled like any other reading.
#[inline(always)]
pub(crate) fn tick(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    if <Dragged as rdil_core::used::Optional>::used().on() {
        tick_made(cx, d, id, c)
    }
}

fn tick_made(cx: &mut Cx, d: Dispatch<'_>, id: ItemId, c: &Ctx) {
    let scale = if c.scale > 0.0 { c.scale } else { 1.0 };
    if let Some(a) = cx.tree.drop_area_mut(id) {
        a.scale = scale;
    }
    // Whatever was dropped this frame lands first, so nothing is still "over" an area it
    // has already been dropped onto.
    drag_land(cx, d);
    external_land(cx, d);
    let t = &cx.tree;
    let Some(a) = t.drop_area(id) else { return };
    // Ours, or else another app's: there is only ever one pointer dragging.
    let outside = !t.drag_active() && t.drops.ext.active;
    let at = if outside { t.drops.ext.at } else { t.drag_position() };
    let keys: Vec<String> = if outside { Vec::new() } else { t.drag_keys().to_vec() };
    // under the drag at all (where it is, its keys)...
    let under = t.get(id).is_some_and(|n| n.laid_out())
        && t.effective_enabled(id)
        && t.shows_at(id, at)
        && if outside { a.accept_keys.is_empty() } else { t.drag_active() && keys_match(&a.accept_keys, &keys) };
    // ...a refusal lasts until the drag leaves it, and while it holds the drag is not over
    // this one...
    let refused = a.refused && under;
    let (was_over, last) = (a.contains_drag, (a.last_x, a.last_y, a.last_proposed, a.supported));
    if let Some(a) = cx.tree.drop_area_mut(id) {
        a.refused = refused;
    }
    // ...and the drag is over one area: the topmost under it that has not refused it.
    // Ours out on the platform, or another app's, is over whichever window the drop target
    // says; an in-app drag only in the window its source is shown in.
    let here = if outside { cx.tree.drops.ext.window } else { cx.tree.drag_source().and_then(|s| cx.tree.window_root_of(s)) };
    let over = under && !refused && cx.tree.area_under_in(at, &keys, outside, here) == Some(id);
    // What the drag allows and proposes now: the handlers hear it as the drag enters, and
    // again as it moves or the keys held change the proposal.
    let (supported, proposed) = if over {
        let (supported, proposed) = cx.tree.current_actions(outside);
        (supported, cx.tree.drop_area(id).map_or(proposed, |a| cx.tree.proposed_to(a, outside, supported, proposed)))
    } else {
        (0, IGNORE_ACTION)
    };
    let (x, y) = in_area(cx, id, at);
    if over != was_over {
        let Some(a) = cx.tree.drop_area_mut(id) else { return };
        a.contains_drag = over;
        if over {
            a.offer(supported, proposed);
            let f = a.on_entered;
            fire(cx, d, f, Args::Drag { x, y });
            // Refused as it entered: not this area's drag. containsDrag stays false, and
            // no move, exit or drop is heard here until it leaves and comes back.
            let Some(a) = cx.tree.drop_area_mut(id) else { return };
            if !a.drop_accepted {
                (a.contains_drag, a.refused, a.last_proposed) = (false, true, -1);
                cx.tree.want_next_frame();
                return;
            }
        } else {
            let f = a.on_exited;
            fire(cx, d, f, Args::None);
        }
    } else if over && (at.x != last.0 || at.y != last.1 || proposed != last.2 || supported != last.3) {
        let Some(a) = cx.tree.drop_area_mut(id) else { return };
        a.offer(supported, proposed);
        let f = a.on_position_changed;
        fire(cx, d, f, Args::Drag { x, y });
    }
    if let Some(a) = cx.tree.drop_area_mut(id) {
        (a.last_x, a.last_y) = (at.x, at.y);
        a.last_proposed = if over { proposed } else { -1 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn a_native_drag_out_is_told_its_end_once() {
        let mut t = Tree::default();
        let told = Rc::new(Cell::new((0, -1)));
        let hear = |told: &Rc<Cell<(i32, i32)>>| {
            let told = told.clone();
            move |action| told.set((told.get().0 + 1, action))
        };
        let files = DragOut { urls: vec!["file:///a".into()], supported: COPY_ACTION, ..DragOut::default() };
        // a platform that cannot: not begun, nothing told
        t.set_drag_out_host(Some(|_, _| false));
        assert!(!t.start_drag_out(&files, hear(&told)));
        t.set_drag_out_host(Some(|_, out| out.item.is_none() && out.urls.len() == 1));
        assert!(t.start_drag_out(&files, hear(&told)));
        assert!(!t.start_drag_out(&files, |_| panic!("one at a time")));
        assert_eq!(told.get(), (0, -1));
        t.drag_out_ended_action(MOVE_ACTION);
        t.drag_out_ended_action(COPY_ACTION);
        assert_eq!(told.get(), (1, MOVE_ACTION));
        // ...and the next one begins
        assert!(t.start_drag_out(&files, |_| {}));
    }
}
