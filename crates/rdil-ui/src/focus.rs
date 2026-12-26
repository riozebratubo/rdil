//! Focus, keys, KeyNavigation and Shortcut (dil_focus.h / dil_focus.cpp).
//!
//! The keyboard model. An item asks for focus (`focus: true`, forceActiveFocus()); within a focus
//! scope the latest request wins; the item with *active* focus is found by walking the
//! scopes down from the root. A key goes first to the Shortcuts, then to the item with
//! active focus and each item holding it: their Keys, their own handling, their
//! KeyNavigation, and Tab and Backtab through the tab chain.
//!
//! What a Keys handler or a Shortcut tells its screen is a [`Fire`], as a pointer
//! handler's is, with the key as [`Args::Key`]; the handler's `event.accepted` is read when
//! the call returns.
//!
//! Not here yet: an item's own key handling (the text editors, R7e), focus proxies' editor
//! side, the overlays' say on Back and on which tree a key goes to, and Alt's tap for the
//! menu bar.

use crate::Cx;
use crate::container::Container;
use crate::input::{Args, Dispatch, Fire};
use crate::item::{ItemId, Kind, Tree};
use crate::values::{Ctx, SizeMode};
use rdil_core::keys;

/// A key, as a handler sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyEvent {
    pub key: i32,
    pub modifiers: i32,
    pub text: String,
    pub auto_repeat: bool,
    pub count: i32,
    pub accepted: bool,
}

/// What `Keys.*` puts beside an element.
#[derive(Clone, Debug)]
pub struct KeysAttached {
    pub enabled: bool,
    pub on_pressed: Option<Fire>,
    pub on_released: Option<Fire>,
    /// Keys.on<Key>Pressed: the key, and what hears it
    pub for_key: Vec<(i32, Fire)>,
    /// onShortcutOverride: heard before any Shortcut; accepting the event keeps the key
    /// from the Shortcuts and sends it on as an ordinary press.
    pub on_override: Option<Fire>,
    /// Keys.priority: AfterItem lets the item's own handling (a text field's typing) see
    /// the key first. BeforeItem, default, is false here.
    pub after_item: bool,
    /// Keys.forwardTo: items that get the key first, in order, while nobody has accepted
    /// it; the handlers here hear it after them.
    pub forward_to: Vec<ItemId>,
    /// Set while the key is with the forwards: one that comes back round passes these Keys
    /// by instead of going round again.
    forwarding: bool,
}

impl Default for KeysAttached {
    fn default() -> KeysAttached {
        KeysAttached { enabled: true, on_pressed: None, on_released: None, for_key: Vec::new(), on_override: None, after_item: false, forward_to: Vec::new(), forwarding: false }
    }
}

/// What `KeyNavigation.*` puts beside an element: where each key moves focus. Mirrored,
/// left and right trade places.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyNavigation {
    pub left: Option<ItemId>,
    pub right: Option<ItemId>,
    pub up: Option<ItemId>,
    pub down: Option<ItemId>,
    pub tab: Option<ItemId>,
    pub backtab: Option<ItemId>,
    /// Only with Keys.priority: Keys.AfterItem, where both come after the item's own
    /// handling: the one the element writes first hears a key first.
    pub before_keys: bool,
}

/// One press of a key sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub key: i32,
    pub modifiers: i32,
}

/// One key sequence: its first press, and the presses that follow it -- "Ctrl+K, Ctrl+C"
/// is Ctrl+K and then { Ctrl+C }.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Combo {
    pub key: i32,
    pub modifiers: i32,
    pub then: Vec<Step>,
}

/// Shortcut: a key combination that works wherever focus is. It takes no room and
/// paints nothing. It answers to its own `enabled` alone -- what holds it being
/// hidden or disabled does not matter -- and it hears the combination before any focused
/// item does. Two enabled Shortcuts with the same combination are ambiguous: each press
/// goes to the next of them, as activatedAmbiguously.
#[derive(Clone, Debug)]
pub struct Shortcut {
    /// `sequence` and `sequences`, as rdilc read them
    pub combos: Vec<Combo>,
    pub enabled: bool,
    pub auto_repeat: bool,
    /// Dil.ApplicationShortcut: heard whichever window or tree has the keys.
    /// Dil.WindowShortcut, the default, only in the one holding it.
    pub application: bool,
    pub on_activated: Option<Fire>,
    pub on_activated_ambiguously: Option<Fire>,
    text: String,
    list: Vec<String>,
}

impl Default for Shortcut {
    fn default() -> Shortcut {
        Shortcut { combos: Vec::new(), enabled: true, auto_repeat: true, application: false, on_activated: None, on_activated_ambiguously: None, text: String::new(), list: Vec::new() }
    }
}

/// A letter is one key in either case, and nobody writes the keypad into a shortcut.
/// Backtab is Shift+Tab's key.
fn same_step(want_key: i32, want_mods: i32, got: Step) -> bool {
    want_mods == got.modifiers && (want_key == got.key || (got.key == keys::Key_Backtab && want_key == keys::Key_Tab))
}

impl Shortcut {
    /// A bound `sequence`: its text, read while running as rdilc reads a literal. Text
    /// that is not a key sequence (and "") adds nothing.
    pub fn set_sequence_text(&mut self, text: &str) {
        if text == self.text {
            return;
        }
        self.text = text.to_string();
        self.read_texts();
    }

    pub fn set_sequence_list(&mut self, list: &[String]) {
        if list == self.list.as_slice() {
            return;
        }
        self.list = list.to_vec();
        self.read_texts();
    }

    pub fn sequence_list(&self) -> &[String] {
        &self.list
    }

    pub fn sequence_text(&self) -> &str {
        &self.text
    }

    /// `sequence` and `sequences` are kept apart, and the Shortcut hears both.
    fn read_texts(&mut self) {
        self.combos.clear();
        let texts: Vec<&str> = (!self.text.is_empty()).then_some(self.text.as_str()).into_iter().chain(self.list.iter().map(String::as_str)).collect();
        for t in texts {
            let Some(presses) = keys::seq::sequence_of(t) else { continue };
            let Some(&(key, modifiers)) = presses.first() else { continue };
            self.combos.push(Combo { key, modifiers, then: presses[1..].iter().map(|&(key, modifiers)| Step { key, modifiers }).collect() });
        }
    }

    /// Whether a press is the first step of one of the sequences.
    pub fn matches(&self, mut key: i32, modifiers: i32) -> bool {
        if (b'a' as i32..=b'z' as i32).contains(&key) {
            key -= 32;
        }
        let got = Step { key, modifiers: modifiers & !keys::KeypadModifier };
        self.combos.iter().any(|k| same_step(k.key, k.modifiers, got))
    }

    /// Whether one of the sequences begins with the presses `done`: (any, one is exactly
    /// them).
    fn continues(&self, done: &[Step]) -> (bool, bool) {
        let (mut any, mut whole) = (false, false);
        for k in &self.combos {
            if done.is_empty() || done.len() > k.then.len() + 1 || !same_step(k.key, k.modifiers, done[0]) {
                continue;
            }
            if !(1..done.len()).all(|i| same_step(k.then[i - 1].key, k.then[i - 1].modifiers, done[i])) {
                continue;
            }
            any = true;
            if done.len() == k.then.len() + 1 {
                whole = true;
            }
        }
        (any, whole)
    }
}

/// What routing learned of a key: what a host hands back to the system when nothing took
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyResult {
    pub serial: u32,
    pub key: i32,
    pub press: bool,
    pub accepted: bool,
}

/// The tree's focus state (dil_focus.cpp's globals).
#[derive(Debug, Default)]
pub(crate) struct FocusState {
    /// every focus request gets a number, so the latest in a scope wins
    stamp: u32,
    /// the items asking for focus
    wanting: Vec<ItemId>,
    /// set_focus_proxy()'s side table, (control, editor): the few controls that forward
    /// focus
    proxies: Vec<(ItemId, ItemId)>,
    /// every Shortcut: the item it is, and what it hears
    shortcuts: Vec<(ItemId, Shortcut)>,
    // Which of several ambiguous Shortcuts the next press of a combination goes to, as
    // the shortcut map counts it.
    ambiguous_key: i32,
    ambiguous_mods: i32,
    ambiguous_next: usize,
    /// A sequence of several presses half pressed: what was pressed so far, where, and
    /// when -- it gives up on one after 1.5 s.
    chord: Vec<Step>,
    chord_root: Option<ItemId>,
    chord_time: f64,
    /// how the focus last came to an item: 1 by Tab, -1 by Backtab, 0 any other way
    arrival: i32,
    /// Whether the keyboard is what is in use (DIL's app::keyboard_navigation()): true
    /// from a key going down, and from anything taking the focus that no pointer gave
    /// it; false from a pointer's press. `Dil.application.keyboardNavigation`.
    keyboard_nav: bool,
    /// bumped when it changes: part of the app's version (screen::app::version)
    nav_version: u32,
    /// a pointer's press, move or release is being routed now (input::route)
    pointer_dispatch: u32,
    /// the screen's own last word on Back, by root
    screen_back: Vec<(ItemId, Fire)>,
    /// the app window's onClosing, by its root: asked when the user closes the window
    close_query: Option<(ItemId, Fire)>,
    /// Back or Escape was taken on its press: its release is taken with it
    took_back: bool,
    /// Alt went down on its own and nothing else has been pressed since: its release is a
    /// bare Alt tap (what puts the keyboard on a menu bar)
    alt_clean: bool,
    pub(crate) key_serial: u32,
    pub(crate) key_results: Vec<KeyResult>,
    /// whether a key could reach anything, as the last routing left it
    pub(crate) key_focus: bool,
}

const CHORD_TIMEOUT: f64 = 1.5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Nav {
    Left,
    Right,
    Up,
    Down,
    Tab,
    Backtab,
}

impl KeyNavigation {
    fn target(&self, d: Nav) -> Option<ItemId> {
        match d {
            Nav::Left => self.left,
            Nav::Right => self.right,
            Nav::Up => self.up,
            Nav::Down => self.down,
            Nav::Tab => self.tab,
            Nav::Backtab => self.backtab,
        }
    }
}

fn modifier_key(key: i32) -> bool {
    key == keys::Key_Shift || key == keys::Key_Control || key == keys::Key_Meta || key == keys::Key_Alt || key == keys::Key_CapsLock
}

/// Tab and Backtab without Ctrl or Alt, as they are taken for the tab chain: Some(forward).
fn tab_direction(ev: &KeyEvent) -> Option<bool> {
    if ev.modifiers & (keys::ControlModifier | keys::AltModifier) != 0 {
        return None;
    }
    if ev.key == keys::Key_Backtab || (ev.key == keys::Key_Tab && ev.modifiers & keys::ShiftModifier != 0) {
        return Some(false);
    }
    (ev.key == keys::Key_Tab).then_some(true)
}

impl Tree {
    // ---- what an element writes ----

    /// The element's `Keys.*`, made the first time one is written.
    pub fn keys(&mut self, id: ItemId) -> Option<&mut KeysAttached> {
        self.get_mut(id).map(|n| &mut **n.keys.get_or_insert_with(Default::default))
    }

    /// The element's `KeyNavigation.*`, made the first time one is written.
    pub fn keynav(&mut self, id: ItemId) -> Option<&mut KeyNavigation> {
        self.get_mut(id).map(|n| &mut **n.keynav.get_or_insert_with(Default::default))
    }

    /// FocusScope: an Item that is its own focus scope. What asks for focus inside
    /// it competes only with what else is inside it.
    pub fn create_focus_scope(&mut self) -> ItemId {
        let it = self.create(Kind::Item(Container::default()));
        if let Some(n) = self.get_mut(it) {
            n.focus_scope = true;
        }
        it
    }

    /// A Shortcut: an item that takes no room and paints nothing.
    pub fn create_shortcut(&mut self, s: Shortcut) -> ItemId {
        let it = self.create(Kind::Item(Container::default()));
        if let Some(n) = self.get_mut(it) {
            n.no_layout = true;
            n.w_mode = SizeMode::Affine;
            n.h_mode = SizeMode::Affine;
        }
        self.focus.shortcuts.push((it, s));
        it
    }

    pub fn shortcut(&self, it: ItemId) -> Option<&Shortcut> {
        self.focus.shortcuts.iter().find(|x| x.0 == it).map(|x| &x.1)
    }

    pub fn shortcut_mut(&mut self, it: ItemId) -> Option<&mut Shortcut> {
        self.focus.shortcuts.iter_mut().find(|x| x.0 == it).map(|x| &mut x.1)
    }

    /// An item going away gives up focus.
    pub(crate) fn focus_forget(&mut self, it: ItemId) {
        rdil_core::vecmap::remove_all(&mut self.focus.wanting, it);
        self.focus.shortcuts.retain(|x| x.0 != it);
        self.focus.proxies.retain(|x| x.0 != it && x.1 != it);
        self.focus.screen_back.retain(|x| x.0 != it);
        if self.focus.close_query.is_some_and(|x| x.0 == it) {
            self.focus.close_query = None;
        }
    }

    /// The app window's `onClosing`, which says whether it refuses the close (unsaved work
    /// it wants to ask about first). The host asks it, through app_window, when the user
    /// closes the window.
    pub fn set_close_query(&mut self, root: ItemId, f: Fire) {
        self.focus.close_query = Some((root, f));
    }

    pub(crate) fn close_query(&self) -> Option<Fire> {
        self.focus.close_query.map(|x| x.1)
    }

    /// The screen's own last word on Back, after everything in the tree has declined it
    /// -- a component's `onBackPressed`, which says whether it took the key.
    pub fn set_screen_back(&mut self, root: ItemId, f: Fire) {
        if !self.focus.screen_back.contains(&(root, f)) {
            self.focus.screen_back.push((root, f));
        }
    }

    // ---- the tree, as focus sees it ----

    /// How far `it` sits below `root`, counting only items that are shown; None when it is
    /// not under `root`, or something on the way is hidden -- a page a StackLayout is not
    /// showing does not get to answer Back.
    fn shown_depth(&self, mut it: ItemId, root: ItemId) -> Option<usize> {
        let mut depth = 0;
        loop {
            if it == root {
                return Some(depth);
            }
            let n = self.get(it)?;
            let up = n.parent?;
            if !n.laid_out() || !self.shows(up, it) {
                return None;
            }
            it = up;
            depth += 1;
        }
    }

    fn top_of(&self, mut it: ItemId) -> ItemId {
        while let Some(p) = self.get(it).and_then(|n| n.parent) {
            it = p;
        }
        it
    }

    /// Whether keys may reach `child`, one of the items `id` holds: it is shown and, where
    /// the holder gates its keys, let in (a StackView's top page, a SwipeView's pages in
    /// view). What focus, the tab chain, Keys.forwardTo and Shortcut ask; a binding's
    /// `visible` and painting stay with shows() alone.
    fn keys_reach(&self, id: ItemId, child: ItemId) -> bool {
        if !self.shows(id, child) {
            return false;
        }
        match self.get(id).map_or(crate::item::KeysGate::Off, |n| n.keys_gate) {
            crate::item::KeysGate::Off => true,
            crate::item::KeysGate::Top(top) => top == Some(child),
            crate::item::KeysGate::InView => {
                let mut view = self.get(id).and_then(|n| n.parent);
                while let Some(v) = view {
                    if self.clips(v) {
                        break;
                    }
                    view = self.get(v).and_then(|n| n.parent);
                }
                let Some(view) = view else { return true };
                let (v, f) = (self.frame(view), self.frame(child));
                f.x < v.x + v.w - 0.5 && f.x + f.w > v.x + 0.5 && f.y < v.y + v.h - 0.5 && f.y + f.h > v.y + 0.5
            }
        }
    }

    /// Shown, and reachable by keys, all the way up: the inherited `visible`.
    /// Enabled-ness is not asked.
    pub fn keys_visible(&self, id: ItemId) -> bool {
        let mut at = Some(id);
        while let Some(it) = at {
            let Some(n) = self.get(it) else { return false };
            if !n.visible || n.parent.is_some_and(|p| !self.keys_reach(p, it)) {
                return false;
            }
            at = n.parent;
        }
        true
    }

    /// Shown and enabled, and so is everything holding it -- shown by what holds it, too,
    /// which a StackLayout's other pages are not.
    pub(crate) fn can_hold(&self, id: ItemId) -> bool {
        let mut at = Some(id);
        while let Some(it) = at {
            let Some(n) = self.get(it) else { return false };
            if !n.visible || !n.enabled || n.parent.is_some_and(|p| !self.keys_reach(p, it)) {
                return false;
            }
            at = n.parent;
        }
        true
    }

    /// The scope an item asks for focus in: the nearest FocusScope holding it, or None for
    /// the scope that is the whole tree.
    fn scope_of(&self, it: ItemId) -> Option<ItemId> {
        let mut at = self.get(it).and_then(|n| n.parent);
        while let Some(p) = at {
            let n = self.get(p)?;
            if n.focus_scope {
                return Some(p);
            }
            at = n.parent;
        }
        None
    }

    /// The item with focus in `scope` -- None for the tree under `top` itself.
    fn focus_in(&self, scope: Option<ItemId>, top: ItemId) -> Option<ItemId> {
        let mut best: Option<(u32, ItemId)> = None;
        for &it in &self.focus.wanting {
            if self.scope_of(it) != scope || (scope.is_none() && self.top_of(it) != top) {
                continue;
            }
            let stamp = self.get(it).map_or(0, |n| n.focus_stamp);
            if best.is_none_or(|b| stamp > b.0) {
                best = Some((stamp, it));
            }
        }
        best.map(|b| b.1)
    }

    /// The item with active focus in the tree under `root`, or None.
    pub fn active_focus_item(&self, root: ItemId) -> Option<ItemId> {
        let mut scope = None;
        for _ in 0..64 {
            let Some(w) = self.focus_in(scope, root) else { return scope };
            if !self.can_hold(w) {
                return scope;
            }
            if !self.get(w).is_some_and(|n| n.focus_scope) {
                return Some(w);
            }
            scope = Some(w);
        }
        scope
    }

    /// The item a control's focus goes to, when it names one.
    pub(crate) fn proxy_of(&self, id: ItemId) -> Option<ItemId> {
        self.focus.proxies.iter().find(|x| x.0 == id).map(|x| x.1)
    }

    /// forceActiveFocus(), `focus` and `activeFocus` on `id` are `proxy`'s: a TextField
    /// and the TextInput it holds, which are one item. None takes it back.
    pub fn set_focus_proxy(&mut self, id: ItemId, proxy: Option<ItemId>) {
        self.focus.proxies.retain(|x| x.0 != id);
        let Some(proxy) = proxy.filter(|&p| p != id && self.get(p).is_some()) else { return };
        let Some((wants, stamp)) = self.get(id).map(|n| (n.wants_focus, n.focus_stamp)) else { return };
        self.focus.proxies.push((id, proxy));
        // `focus: true` written on the control was asked for before it named its editor:
        // the request is the editor's, at the place it had among the others
        if wants {
            if let Some(n) = self.get_mut(id) {
                n.wants_focus = false;
            }
            rdil_core::vecmap::remove_all(&mut self.focus.wanting, id);
            if let Some(n) = self.get_mut(proxy) {
                n.focus_stamp = stamp;
                if !n.wants_focus {
                    n.wants_focus = true;
                    self.focus.wanting.push(proxy);
                }
            }
        }
    }

    /// Whether the keyboard is what is in use: see `FocusState::keyboard_nav`.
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
        if let Some(to) = self.proxy_of(id) {
            // asked for through the editor; given up, the editor's goes with it
            self.set_focus(to, on);
            if on {
                return;
            }
        }
        if on {
            self.focus.stamp += 1;
            let stamp = self.focus.stamp;
            let Some(n) = self.get_mut(id) else { return };
            n.focus_stamp = stamp;
            if !n.wants_focus {
                n.wants_focus = true;
                self.focus.wanting.push(id);
            }
            return;
        }
        let Some(n) = self.get_mut(id) else { return };
        if !n.wants_focus {
            return;
        }
        n.wants_focus = false;
        rdil_core::vecmap::remove_all(&mut self.focus.wanting, id);
    }

    /// `focus`: asked for, and not asked for since by anything else in the same
    /// scope.
    /// Whether the item itself asked for focus (`focus: true`, forceActiveFocus), whoever
    /// holds it now: what a control that hands its focus on reads (DIL's `wants_focus`).
    pub fn wants_focus(&self, id: ItemId) -> bool {
        self.get(id).is_some_and(|n| n.wants_focus)
    }

    pub fn has_focus(&self, id: ItemId) -> bool {
        if let Some(to) = self.proxy_of(id) {
            return self.has_focus(to);
        }
        self.get(id).is_some_and(|n| n.wants_focus) && self.focus_in(self.scope_of(id), self.top_of(id)) == Some(id)
    }

    /// `activeFocus`: the item keys go to, or a FocusScope holding it.
    pub fn active_focus(&self, id: ItemId) -> bool {
        if let Some(to) = self.proxy_of(id) {
            return self.active_focus(to);
        }
        let Some(a) = self.active_focus_item(self.top_of(id)) else { return false };
        // An item that is not shown has no active focus: `focus: true` on a
        // field in a hidden bar asks for it, and it comes when the bar shows.
        if !self.keys_visible(a) {
            return false;
        }
        let mut at = Some(a);
        while let Some(p) = at {
            let Some(n) = self.get(p) else { return false };
            if p == id {
                return p == a || n.focus_scope || n.focus_within;
            }
            at = n.parent;
        }
        false
    }

    /// forceActiveFocus(): focus here, and in every scope holding it.
    pub fn force_active_focus(&mut self, id: ItemId) {
        if let Some(to) = self.proxy_of(id) {
            return self.force_active_focus(to);
        }
        self.set_focus(id, true);
        let mut at = self.get(id).and_then(|n| n.parent);
        while let Some(p) = at {
            let Some(n) = self.get(p) else { break };
            let (scope, up) = (n.focus_scope, n.parent);
            if scope {
                self.set_focus(p, true);
            }
            at = up;
        }
    }

    /// How the focus last came to an item -- 1 by Tab, -1 by Backtab (Shift+Tab), 0 any
    /// other way (asked for, a press).
    pub fn focus_arrival(&self) -> i32 {
        self.focus.arrival
    }

    /// Once a frame, after keys are delivered: every item that lost focus to a later
    /// request in its scope forgets it asked, so it does not get focus back when the
    /// winner gives it up -- focus is taken, not queued. Says whether a key could
    /// reach anything: an item with active focus, or an enabled Shortcut.
    pub(crate) fn focus_settle(&mut self, root: ItemId) -> bool {
        let mut i = self.focus.wanting.len();
        while i > 0 {
            i -= 1;
            let it = self.focus.wanting[i];
            if self.top_of(it) != root || self.focus_in(self.scope_of(it), root) == Some(it) {
                continue;
            }
            if let Some(n) = self.get_mut(it) {
                n.wants_focus = false;
            }
            self.focus.wanting.remove(i);
        }
        if self.active_focus_item(root).is_some() {
            return true;
        }
        self.focus.shortcuts.iter().any(|(it, s)| s.enabled && (s.application || self.top_of(*it) == root))
    }

    // ---- the tab chain ----

    fn collect_tab(&self, it: ItemId, out: &mut Vec<ItemId>) {
        let Some(n) = self.get(it) else { return };
        // a hidden or disabled item is skipped with everything it holds
        if !n.laid_out() || !n.enabled {
            return;
        }
        if n.active_focus_on_tab {
            out.push(it);
        }
        for &ch in n.kids() {
            if self.keys_reach(it, ch) {
                self.collect_tab(ch, out);
            }
        }
    }

    /// Whether `a` comes before `b` in tree order; what holds `b` comes before it.
    fn before_in_tree(&self, a: ItemId, b: ItemId) -> bool {
        let chain = |mut it: ItemId| {
            let mut v = vec![it];
            while let Some(p) = self.get(it).and_then(|n| n.parent) {
                v.push(p);
                it = p;
            }
            v
        };
        let (pa, pb) = (chain(a), chain(b));
        if pa.last() != pb.last() {
            return false;
        }
        // from the top down
        let (mut ia, mut ib) = (pa.len(), pb.len());
        while ia > 0 && ib > 0 && pa[ia - 1] == pb[ib - 1] {
            ia -= 1;
            ib -= 1;
        }
        if ia == 0 || ib == 0 {
            return ia == 0 && ib != 0; // a holds b
        }
        let at = pa[ia]; // where the two part
        for &ch in self.get(at).map_or(&[][..], |n| n.kids()) {
            if ch == pa[ia - 1] {
                return true;
            }
            if ch == pb[ib - 1] {
                return false;
            }
        }
        false
    }

    /// The item Tab (forward) or Backtab moves to from `from`: the next one in tree order
    /// with activeFocusOnTab that is shown and enabled, wrapping round.
    pub fn next_in_chain(&self, root: ItemId, from: Option<ItemId>, forward: bool) -> Option<ItemId> {
        let mut chain = Vec::new();
        self.collect_tab(root, &mut chain);
        if chain.is_empty() {
            return None;
        }
        let n = chain.len();
        // Where `from` stands: a stop of the chain, or -- one that is no stop -- between
        // the stops before it in the tree and those after, walking on from wherever it
        // starts. From nowhere (the top, the window) the chain starts at its ends.
        let at = from.and_then(|f| chain.iter().rposition(|&x| x == f));
        let (at, steps) = match at {
            Some(at) => {
                if forward {
                    return Some(chain[(at + 1) % n]);
                }
                (at, n - 1)
            }
            None => {
                let Some(f) = from.filter(|&f| f != root && self.top_of(f) == root) else {
                    return Some(if forward { chain[0] } else { chain[n - 1] });
                };
                let before = chain.iter().filter(|&&stop| self.before_in_tree(stop, f)).count();
                if forward {
                    return Some(chain[before % n]);
                }
                (before, n) // going back from just after the stops before it
            }
        };
        // Backwards, a FocusScope that is a stop itself, holds `from` and has the focus
        // now is passed over: forcing focus on it hands it straight
        // back to what it holds, so Shift+Tab from the first stop inside such a scope
        // never left it.
        for step in 1..=steps {
            let to = chain[(at + n * 2 - step) % n];
            let scope = self.get(to).is_some_and(|x| x.focus_scope);
            let inside = from.is_some_and(|f| f != to && self.holds(Some(to), Some(f)));
            if !(scope && self.active_focus(to) && inside) {
                return Some(to);
            }
        }
        None
    }

    /// Focus moved along the tab chain to `to`.
    fn tab_arrive(&mut self, to: ItemId, forward: bool) {
        self.force_active_focus(to);
        self.focus.arrival = if forward { 1 } else { -1 };
    }

    // ---- KeyNavigation ----

    /// KeyNavigation's half of a key: moves focus and accepts a press it has a target for,
    /// and accepts the release of such a key. The rule for a target that is hidden or
    /// disabled: go on to where that one's KeyNavigation points the same way, until
    /// something can take focus or the chain comes round.
    fn navigate(&mut self, it: ItemId, key: i32, press: bool) -> bool {
        let Some(n) = self.get(it) else { return false };
        let Some(nav) = n.keynav.as_deref().copied() else { return false };
        let m = n.mirrored();
        let d = match key {
            k if k == keys::Key_Left => {
                if m { Nav::Right } else { Nav::Left }
            }
            k if k == keys::Key_Right => {
                if m { Nav::Left } else { Nav::Right }
            }
            k if k == keys::Key_Up => Nav::Up,
            k if k == keys::Key_Down => Nav::Down,
            k if k == keys::Key_Tab => Nav::Tab,
            k if k == keys::Key_Backtab => Nav::Backtab,
            _ => return false,
        };
        let Some(mut to) = nav.target(d) else { return false };
        if !press {
            return true;
        }
        let mut seen: Vec<ItemId> = Vec::new();
        loop {
            if self.can_hold(to) {
                self.force_active_focus(to);
                break;
            }
            seen.push(to);
            let next = self.get(to).and_then(|n| n.keynav.as_deref()).and_then(|k| k.target(d));
            match next {
                Some(next) if !seen.contains(&next) => to = next,
                _ => break,
            }
        }
        true
    }

    /// A key that went to the routing, and whether anything took it.
    pub fn key_results(&self) -> &[KeyResult] {
        &self.focus.key_results
    }

    /// Whether a key could reach anything, as the last routing left it: an item with
    /// active focus, or an enabled Shortcut.
    pub fn wants_keys(&self) -> bool {
        self.focus.key_focus
    }
}

/// Tells the screen of a key, now; the event comes back as the handler left it.
fn fire_key(cx: &mut Cx, d: Dispatch<'_>, f: Fire, ev: &mut KeyEvent) {
    let mut args = Args::Key(std::mem::take(ev));
    d(cx, f, &mut args);
    if let Args::Key(k) = args {
        *ev = k;
    }
}

/// Keys' half of a key.
fn keys_handle(cx: &mut Cx, d: Dispatch<'_>, it: ItemId, ev: &mut KeyEvent, press: bool) -> bool {
    let Some(k) = cx.tree.get(it).and_then(|n| n.keys.as_deref()) else { return false };
    if !k.enabled {
        return false;
    }
    let (for_key, on_pressed, on_released) = (k.for_key.iter().find(|fk| fk.0 == ev.key).map(|fk| fk.1), k.on_pressed, k.on_released);
    ev.accepted = false;
    if press {
        if let Some(f) = for_key {
            ev.accepted = true;
            fire_key(cx, d, f, ev);
        }
        if let Some(f) = on_pressed.filter(|_| !ev.accepted) {
            fire_key(cx, d, f, ev);
        }
    } else if let Some(f) = on_released {
        fire_key(cx, d, f, ev);
    }
    ev.accepted
}

/// Keys' part in a key, in a fixed order: the items Keys.forwardTo names first, each hearing
/// it as a key of its own -- its Keys, itself, its KeyNavigation, and the tab chain from
/// where it stands if it is a stop -- and only then the handlers written here. A key that
/// comes back round to an item while it is forwarding passes its Keys by.
fn keys_part(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, it: ItemId, ev: &mut KeyEvent, press: bool, depth: u32) -> bool {
    let Some(k) = cx.tree.get_mut(it).and_then(|n| n.keys.as_deref_mut()) else { return false };
    if !k.enabled || k.forwarding {
        return false;
    }
    k.forwarding = true;
    let forwards = k.forward_to.clone();
    let mut accepted = false;
    for f in forwards {
        if accepted {
            break;
        }
        // shown all the way up, as isVisible() is
        if f == it || !cx.tree.keys_visible(f) {
            continue;
        }
        // The control this is the editor of -- a TextField and its TextInput, one item
        // only the control's Keys here, before the editor types. What comes
        // after an item's own handling is the control's on the key's way up.
        if cx.tree.proxy_of(f) == Some(it) {
            accepted = keys_part(cx, d, c, f, ev, press, depth + 1);
            continue;
        }
        accepted = offer(cx, d, c, f, ev, press, depth + 1);
        if !accepted
            && press
            && cx.tree.get(f).is_some_and(|n| n.active_focus_on_tab)
            && let Some(forward) = tab_direction(ev)
        {
            let top = cx.tree.top_of(f);
            accepted = tab_move_sets(cx, top, Some(f), forward);
        }
    }
    let Some(k) = cx.tree.get_mut(it).and_then(|n| n.keys.as_deref_mut()) else { return accepted };
    k.forwarding = false;
    if !accepted {
        accepted = keys_handle(cx, d, it, ev, press);
    }
    accepted
}

/// A key offered to one item, in a fixed order: Keys first -- its priority is BeforeItem
/// unless written otherwise -- then the item's own handling, then KeyNavigation, whose
/// priority is AfterItem. With Keys.priority: Keys.AfterItem both come after the
/// item, the one the element wrote first first.
fn offer(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, it: ItemId, ev: &mut KeyEvent, press: bool, depth: u32) -> bool {
    if depth > 8 {
        return false; // two items forwarding to each other
    }
    let Some(n) = cx.tree.get(it) else { return false };
    let after = n.keys.as_deref().is_some_and(|k| k.after_item);
    let nav = n.keynav.as_deref().copied();
    let mut accepted = false;
    if !after {
        accepted = keys_part(cx, d, c, it, ev, press, depth);
    }
    // the item's own handling of the key: the text editors
    if !accepted && press && cx.tree.text_input(it).is_some() {
        accepted = crate::textinput::key_press(cx, d, c, it, ev.key, ev.modifiers, &ev.text);
    }
    if !accepted && press {
        accepted = cx.tree.list_key_press(it, ev.key) || crate::tableview::key_press(cx, &mut *d, it, ev);
    }
    if accepted {
        return true;
    }
    let nav_first = nav.is_some_and(|k| !after || k.before_keys);
    if nav_first {
        accepted = cx.tree.navigate(it, ev.key, press);
    }
    if !accepted && after {
        accepted = keys_part(cx, d, c, it, ev, press, depth);
    }
    if !accepted && !nav_first && nav.is_some() {
        accepted = cx.tree.navigate(it, ev.key, press);
    }
    accepted
}

/// A key press and its release offered to `from` and each item holding it, up to `top`
/// and no further: whether the press was taken. What a screen reader's adjust uses.
pub fn offer_key(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, from: ItemId, top: ItemId, key: i32) -> bool {
    let mut accepted = false;
    for press in [true, false] {
        let mut ev = KeyEvent { key, count: 1, ..KeyEvent::default() };
        let mut taken = false;
        let mut at = Some(from);
        while let Some(it) = at.filter(|_| !taken) {
            taken = offer(cx, d, c, it, &mut ev, press, 0);
            if it == top {
                break;
            }
            at = cx.tree.get(it).and_then(|n| n.parent);
        }
        if press {
            accepted = taken;
        }
    }
    accepted
}

fn shortcuts_take(cx: &mut Cx, d: Dispatch<'_>, root: ItemId, ev: &KeyEvent, now: f64) -> bool {
    // a modifier pressed on its way to a key is no press of the sequence
    if modifier_key(ev.key) {
        return false;
    }
    let t = &mut cx.tree;
    if !t.focus.chord.is_empty() && (now - t.focus.chord_time > CHORD_TIMEOUT || t.focus.chord_root != Some(root)) {
        t.focus.chord.clear();
    }
    // a held key repeating is not the next press
    if !t.focus.chord.is_empty() && ev.auto_repeat {
        return true;
    }
    let mut step = Step { key: ev.key, modifiers: ev.modifiers & !keys::KeypadModifier };
    if (b'a' as i32..=b'z' as i32).contains(&step.key) {
        step.key -= 32;
    }
    // Not inside anything hidden, or on a page not shown.
    let live: Vec<usize> = (0..t.focus.shortcuts.len())
        .filter(|&i| {
            let (it, s) = &t.focus.shortcuts[i];
            s.enabled && (s.application || t.top_of(*it) == root) && t.keys_visible(*it)
        })
        .collect();
    // Presses so far plus this one: a whole sequence fires; the start of a longer one
    // waits for the next press.
    let mut hits: Vec<usize> = Vec::new();
    for attempt in 0..2 {
        // The second attempt is a fresh start, for a press that did not carry the sequence
        // on.
        let pending = attempt == 0 && !t.focus.chord.is_empty();
        if attempt == 1 {
            if t.focus.chord.is_empty() {
                break;
            }
            t.focus.chord.clear();
        }
        let mut done = t.focus.chord.clone();
        done.push(step);
        let mut partial = false;
        for &i in &live {
            match t.focus.shortcuts[i].1.continues(&done) {
                (true, true) => hits.push(i),
                (true, false) => partial = true,
                _ => {}
            }
        }
        if !hits.is_empty() {
            break;
        }
        if partial {
            t.focus.chord = done;
            t.focus.chord_root = Some(root);
            t.focus.chord_time = now;
            return true;
        }
        if pending && ev.key == keys::Key_Escape {
            t.focus.chord.clear();
            return true; // Escape gives a half-pressed sequence up, and goes no further
        }
    }
    t.focus.chord.clear();
    if hits.is_empty() {
        return false;
    }
    if ev.key != t.focus.ambiguous_key || ev.modifiers != t.focus.ambiguous_mods {
        t.focus.ambiguous_key = ev.key;
        t.focus.ambiguous_mods = ev.modifiers;
        t.focus.ambiguous_next = 0;
    }
    let pick = if hits.len() == 1 { 0 } else { t.focus.ambiguous_next % hits.len() };
    t.focus.ambiguous_next = if hits.len() == 1 { 0 } else { (pick + 1) % hits.len() };
    // A held key's repeats go nowhere when the Shortcut they would reach does not want
    // them -- and are still taken.
    let s = &t.focus.shortcuts[hits[pick]].1;
    if ev.auto_repeat && !s.auto_repeat {
        return true;
    }
    let f = if hits.len() == 1 { s.on_activated } else { s.on_activated_ambiguously };
    crate::input::fire(cx, d, f, Args::None);
    true
}

/// A key the host pushed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyInput {
    pub press: bool,
    pub key: i32,
    pub modifiers: i32,
    pub text: String,
    pub auto_repeat: bool,
    pub serial: u32,
}

/// Delivers a key press or release through the tree under `root`: Shortcuts, then the item
/// with active focus and each item holding it -- their KeyNavigation and Keys, and Tab and
/// Backtab through the tab chain.
pub(crate) fn deliver(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, root: ItemId, e: &KeyInput) {
    let press = e.press;
    let note = |cx: &mut Cx, accepted: bool| cx.tree.focus.key_results.push(KeyResult { serial: e.serial, key: e.key, press, accepted });
    // A bare Alt tap: Alt down on its own, then up, with no other key between. Its own
    // auto-repeat keeps the tap alive. A menu bar in the window hears it (menubar.rs).
    {
        let others = keys::ControlModifier | keys::ShiftModifier | keys::MetaModifier;
        if press {
            if e.key != keys::Key_Alt {
                cx.tree.focus.alt_clean = false;
            } else if !e.auto_repeat {
                cx.tree.focus.alt_clean = e.modifiers & others == 0;
            }
        } else if e.key == keys::Key_Alt {
            let tap = cx.tree.focus.alt_clean && e.modifiers & others == 0;
            cx.tree.focus.alt_clean = false;
            if tap && crate::menubar::listens_for_alt(cx) {
                crate::menubar::toggle_keys(cx, &mut *d, root);
            }
        }
    }
    // Back's and Escape's release is taken with a press that was: Android acts on that
    // half, so handing it back would leave the app.
    if (e.key == keys::Key_Back || e.key == keys::Key_Escape) && !press && cx.tree.focus.took_back {
        cx.tree.focus.took_back = false;
        note(cx, true);
        return;
    }
    // Back and Escape close what is open above the screen before anything in the tree
    // hears them, and the key goes no further.
    if (e.key == keys::Key_Back || e.key == keys::Key_Escape) && press {
        // each press says afresh whether its release is taken
        cx.tree.focus.took_back = crate::swipe::take_back_key(cx, &mut *d);
        if cx.tree.focus.took_back {
            note(cx, true);
            return;
        }
    }
    let mut ev = KeyEvent { key: e.key, modifiers: e.modifiers, text: e.text.clone(), auto_repeat: e.auto_repeat, count: 1, accepted: false };
    // A Window of its own: the frame's root is an empty item of the host's, and the
    // keys belong to what the Window holds, and so do its Shortcuts, 
    // WindowShortcut has them (DIL's overlay::window_root).
    let base = crate::popup::overlay::window_root(cx).unwrap_or(root);
    // A field being typed in inside a dialog is in the dialog's tree, not the screen's:
    // the keys go there, Tab included.
    let tree = crate::popup::overlay::key_root(cx).unwrap_or(base);
    let target = cx.tree.active_focus_item(tree);
    // An item whose Keys accepts onShortcutOverride takes the key before any Shortcut
    // hears it; it is asked up the chain.
    let mut overridden = false;
    let mut at = target;
    while let Some(it) = at.filter(|_| press && !overridden) {
        overridden = cx.tree.edit_overrides_shortcut(it, ev.key, ev.modifiers);
        let Some(n) = cx.tree.get(it) else { break };
        at = n.parent;
        if let Some(f) = n.keys.as_deref().filter(|k| k.enabled && !overridden).and_then(|k| k.on_override) {
            ev.accepted = false;
            fire_key(cx, d, f, &mut ev);
            overridden = ev.accepted;
        }
    }
    ev.accepted = false;
    if press && !overridden && shortcuts_take(cx, d, base, &ev, c.time) {
        // (Back's release goes with a press that was taken, as below)
        if e.key == keys::Key_Back || e.key == keys::Key_Escape {
            cx.tree.focus.took_back = true;
        }
        note(cx, true);
        return;
    }
    let tabbing = if press { tab_direction(&ev) } else { None };
    let mut accepted = false;
    // A control whose editor's `Keys.forwardTo` names it has heard the key already: on the
    // way up it is then itself and its KeyNavigation.
    let mut proxied = None;
    if let Some(t) = target {
        let forwards = cx.tree.get(t).and_then(|n| n.keys.as_deref()).filter(|k| k.enabled).map(|k| k.forward_to.clone()).unwrap_or_default();
        let mut up = cx.tree.get(t).and_then(|n| n.parent);
        while let Some(p) = up.filter(|_| proxied.is_none()) {
            if cx.tree.proxy_of(p) == Some(t) && forwards.contains(&p) {
                proxied = Some(p);
            }
            up = cx.tree.get(p).and_then(|n| n.parent);
        }
    }
    // What holds the item with focus may take a key before that item does: a table's
    // Return and Escape, while a cell's editor has focus.
    let mut up = target;
    while let Some(it) = up.filter(|_| press && !accepted) {
        accepted = crate::tableview::pre_key(cx, &mut *d, it, &ev);
        up = cx.tree.get(it).and_then(|n| n.parent);
    }
    let mut at = target;
    while let Some(it) = at.filter(|_| !accepted) {
        // Keys, KeyNavigation, Keys.forwardTo and the item's own handling, in the order
        // Keys.priority gives.
        if Some(it) == proxied {
            if press && cx.tree.text_input(it).is_some() {
                accepted = crate::textinput::key_press(cx, d, c, it, ev.key, ev.modifiers, &ev.text);
            }
            if !accepted {
                accepted = cx.tree.navigate(it, ev.key, press);
            }
        } else {
            accepted = offer(cx, d, c, it, &mut ev, press, 0);
        }
        // An item in the tab chain moves focus along it before anything holding it hears
        // the key.
        if !accepted
            && let Some(forward) = tabbing
            && cx.tree.get(it).is_some_and(|n| n.active_focus_on_tab)
        {
            accepted = tab_move_sets(cx, tree, Some(it), forward);
        }
        at = cx.tree.get(it).and_then(|n| n.parent);
    }
    // ...and so does the top, the window, when nothing on the way did.
    if !accepted && let Some(forward) = tabbing {
        accepted = tab_move_sets(cx, tree, None, forward);
    }
    // Back and Escape nothing in the tree took: the page stacks (swipe.rs
    // take_back_key_late), a press taken there or in the tree taking its release too.
    if press && (e.key == keys::Key_Back || e.key == keys::Key_Escape) {
        if !accepted {
            accepted = crate::swipe::take_back_key_late(cx, &mut *d);
        }
        if accepted {
            cx.tree.focus.took_back = true;
        }
    }
    // The screen's own onBackPressed is the last stop before the system gets the key
    // back. Its release is taken with it.
    if !accepted && press && (e.key == keys::Key_Back || e.key == keys::Key_Escape) {
        // The innermost first: a component held by the screen -- a page, a panel -- is
        // asked before the screen that holds it; one not shown is not asked.
        let mut backs: Vec<(usize, Fire)> = cx.tree.focus.screen_back.iter().filter_map(|x| cx.tree.shown_depth(x.0, root).map(|depth| (depth, x.1))).collect();
        backs.sort_by_key(|b| std::cmp::Reverse(b.0)); // (stable: as registered)
        for (_, f) in backs {
            let mut args = Args::Accept(false);
            d(cx, f, &mut args);
            if args == Args::Accept(true) {
                cx.tree.focus.took_back = true;
                accepted = true;
                break;
            }
        }
    }
    note(cx, accepted);
}

/// A page's own onBackPressed, and those of what it holds, innermost first: whether one
/// took the key (DIL's overlay::ask_screen_back_of: a Navigator asks the routed page
/// before it pops it).
pub fn ask_screen_back_of(cx: &mut Cx, d: Dispatch<'_>, page: ItemId) -> bool {
    let mut backs: Vec<(usize, Fire)> = cx.tree.focus.screen_back.iter().filter_map(|x| cx.tree.shown_depth(x.0, page).map(|depth| (depth, x.1))).collect();
    backs.sort_by_key(|b| std::cmp::Reverse(b.0));
    for (_, f) in backs {
        let mut args = Args::Accept(false);
        d(cx, f, &mut args);
        if args == Args::Accept(true) {
            return true;
        }
    }
    false
}

/// One step along the tab chain from `from`: false when there is nowhere to go. A set
/// that keeps one checked -- radio buttons, the tabs of a bar, a navigation bar's items
/// -- is one stop, as a desktop's is: Tab leaves it from any of its members and comes
/// into it on the checked one, and the arrows walk it (ButtonBase). DIL's tab_move with
/// focus::set_tab_sets (controls review 2026-12-25d: a bar of six tabs was six Tabs to
/// cross).
fn tab_move_sets(cx: &mut Cx, tree: ItemId, from: Option<ItemId>, forward: bool) -> bool {
    let mut to = cx.tree.next_in_chain(tree, from, forward);
    // Out of the set `from` is one of...
    if let Some(f) = from {
        for _ in 0..256 {
            match to {
                Some(t) if t != f && crate::checkgroup::check_peer(cx, f, t) => to = cx.tree.next_in_chain(tree, Some(t), forward),
                _ => break,
            }
        }
    }
    let Some(first) = to.filter(|&t| Some(t) != from) else { return false };
    // ...and into another on its checked member, when that is a stop.
    let mut land = first;
    if let Some(on) = crate::checkgroup::check_set_checked(cx, first) {
        let mut at = Some(first);
        for _ in 0..256 {
            match at {
                Some(a) if a != on => {
                    at = cx.tree.next_in_chain(tree, Some(a), forward).filter(|&n| n != first && (n == on || crate::checkgroup::check_peer(cx, first, n)));
                }
                _ => break,
            }
        }
        if at == Some(on) {
            land = on;
        }
    }
    cx.tree.tab_arrive(land, forward);
    true
}

#[cfg(test)]
mod proxy_tests {
    use crate::item::{Kind, Tree};

    #[test]
    fn a_controls_focus_is_its_editors() {
        let mut t = Tree::new();
        let root = t.create(Kind::Item(Default::default()));
        let field = t.create(Kind::Item(Default::default()));
        let editor = t.create(Kind::Item(Default::default()));
        for (child, parent) in [(field, root), (editor, field)] {
            t.get_mut(child).unwrap().parent = Some(parent);
            t.get_mut(parent).unwrap().kids_mut().unwrap().push(child);
        }
        t.set_focus(field, true);
        t.set_focus_proxy(field, Some(editor));
        assert_eq!(t.active_focus_item(root), Some(editor));
        assert!(t.has_focus(field) && t.active_focus(field));
        t.set_focus(field, false);
        assert_eq!(t.active_focus_item(root), None);
        t.force_active_focus(field);
        assert!(t.active_focus(editor));
        t.set_focus_proxy(field, None);
        assert!(!t.active_focus(field));
    }
}
