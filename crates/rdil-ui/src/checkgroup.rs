//! Exclusive checkable controls (dil_checkgroup.h / .cpp): what a ButtonGroup needs that
//! no single control can do by itself.
//!
//! A CheckBox, a RadioButton or a checkable Button is a DIL component, and two of them
//! are different types with nothing in common: one cannot uncheck the other. So each
//! tells this registry about itself -- where it is, which group it belongs to, and how to
//! set its `checked` -- and the registry keeps one of them checked at a time.
//!
//! Everything here is called from the `native { }` bodies in controls/common/*.dil;
//! nothing else uses it.
//!
//! Where DIL keys a control by its address, a control here is its instance's root item
//! (D42, D59), which is also its handle: what a group's `checkedButton` is given. The
//! registry is the context's ([`Cx`]), not the process's (D31). What DIL calls through a
//! function pointer is a [`Fire`] for one of the control's own functions (D59), called
//! through the dispatcher the native body hands in.
//!
//! The members live in a map; each group keeps its members, and the checked ones among
//! them, in join order. So finding a member, a group's state and the button it shows each
//! cost a lookup, not a walk of every checkable in the app. Checked members of no group
//! (`autoExclusive` siblings) are kept in a set of their own; that set is small (one per
//! radio set), and it is walked to find the siblings: an item's parent is read as it is
//! now, never cached.

use crate::call::{Call, call};
use crate::cx::Cx;
use crate::input::{Dispatch, Fire};
use crate::item::ItemId;
use crate::side::ByItem;
use rdil_core::vecmap::VecMap;

#[derive(Clone, Copy, Debug)]
struct Member {
    me: ItemId,
    /// `set(checked: bool)`: how the registry unchecks it
    set: Fire,
    group: Option<ItemId>,
    auto_exclusive: bool,
    checked: bool,
    /// when it first joined: the order a set is walked in
    seq: u64,
}

#[derive(Clone, Copy, Debug)]
struct Group {
    me: ItemId,
    /// `set_button(button: Item)`: the handle of the checked control, none for none
    set_button: Fire,
    /// `set_state(state: int)`: 0 unchecked, 1 partially checked, 2 checked
    set_state: Fire,
    /// `clicked(button: Item)`: whichever control was clicked
    clicked: Fire,
    exclusive: bool,
}

/// One group's members, in join order (by when each first joined).
type Ordered = VecMap<u64, ItemId>;

#[derive(Default, Debug)]
struct Set {
    all: Ordered,
    on: Ordered,
}

/// The context's check groups.
#[derive(Default, Debug)]
pub(crate) struct Checks {
    members: ByItem<Member>,
    sets: ByItem<Set>,
    /// The checked members of no group that answer for their siblings.
    loose_on: ByItem<()>,
    seq: u64,
    /// While a group sets all of its members at once (group_check_all), it is refreshed
    /// once, at the end, not once for each member.
    batch: Option<ItemId>,
    groups: Vec<Group>,
}

impl Checks {
    fn set_of(&self, h: Option<ItemId>) -> Option<&Set> {
        self.sets.get(&h?)
    }

    /// The member taken out of, and put back into, the sets that answer for it. Every
    /// change of its `group`, `checked` or `auto_exclusive` goes between the two.
    fn unindex(&mut self, m: &Member) {
        if let Some(g) = m.group
            && let Some(s) = self.sets.get_mut(&g)
        {
            s.all.remove(&m.seq);
            s.on.remove(&m.seq);
            if s.all.is_empty() {
                self.sets.remove(&g);
            }
        }
        self.loose_on.remove(&m.me);
    }

    fn index(&mut self, m: &Member) {
        if let Some(g) = m.group {
            let s = self.sets.or_insert_with(g, Set::default);
            s.all.insert(m.seq, m.me);
            if m.checked {
                s.on.insert(m.seq, m.me);
            }
        } else if m.auto_exclusive && m.checked {
            self.loose_on.insert(m.me, ());
        }
    }

    fn set_checked(&mut self, me: ItemId, on: bool) {
        let Some(m) = self.members.get(&me).copied() else { return };
        self.unindex(&m);
        let m = Member { checked: on, ..m };
        self.members.insert(me, m);
        self.index(&m);
    }

    /// 0 none checked, 1 some, 2 all; the second answer is the first checked member, in
    /// join order.
    fn state_of(&self, h: Option<ItemId>) -> (i32, Option<ItemId>) {
        let Some(s) = self.set_of(h) else { return (0, None) };
        if s.all.is_empty() || s.on.is_empty() {
            return (0, None);
        }
        let on = s.on.values().copied().find(|me| self.members.contains_key(me));
        (if s.on.len() == s.all.len() { 2 } else { 1 }, on)
    }

    /// The members of a group, the checked ones or all, in join order.
    fn list_of(&self, h: Option<ItemId>, checked_only: bool) -> Vec<ItemId> {
        self.set_of(h).map_or(Vec::new(), |s| (if checked_only { &s.on } else { &s.all }).values().copied().collect())
    }
}

/// The group a handle names, while the group's instance is still there.
fn find_group(cx: &Cx, h: Option<ItemId>) -> Option<Group> {
    let h = h?;
    cx.tree.get(h)?;
    cx.checks.groups.iter().find(|g| g.me == h).copied()
}

fn together(cx: &Cx, a: &Member, b: &Member) -> bool {
    if a.me == b.me {
        return false;
    }
    if a.group.is_some() || b.group.is_some() {
        return a.group == b.group;
    }
    let parent = |me: ItemId| cx.tree.get(me).map(|n| n.parent);
    a.auto_exclusive && b.auto_exclusive && parent(a.me).is_some() && parent(a.me) == parent(b.me)
}

fn refresh(cx: &mut Cx, d: Dispatch<'_>, h: Option<ItemId>) {
    if h.is_some() && h == cx.checks.batch {
        return;
    }
    let Some(g) = find_group(cx, h) else { return };
    let (state, on) = cx.checks.state_of(h);
    call(cx, d, Some(g.set_button), Call::new().item(on));
    // still there: the handler may have destroyed it
    if find_group(cx, h).is_some() {
        call(cx, d, Some(g.set_state), Call::new().num(f64::from(state)));
    }
}

fn set_each(cx: &mut Cx, d: Dispatch<'_>, who: &[ItemId], on: bool) {
    for &me in who {
        let Some(m) = cx.checks.members.get(&me).copied() else { continue };
        if m.checked == on {
            continue; // a handler before it already did it
        }
        cx.checks.set_checked(me, on);
        call(cx, d, Some(m.set), Call::new().flag(on)); // the member may be gone after this
    }
}

fn only(cx: &mut Cx, d: Dispatch<'_>, winner: Member) {
    // (a copy: the members may change under set_each())
    let g = find_group(cx, winner.group);
    if g.is_some_and(|g| !g.exclusive) {
        return;
    }
    if g.is_none() && !winner.auto_exclusive {
        return;
    }
    let off: Vec<ItemId> = if winner.group.is_some() {
        cx.checks.list_of(winner.group, true).into_iter().filter(|&me| me != winner.me).collect()
    } else {
        // (in join order: DIL walks a hash set here, whose order is the addresses')
        let mut v: Vec<(u64, ItemId)> = cx.checks.loose_on.keys().filter_map(|me| cx.checks.members.get(me)).filter(|m| m.me != winner.me && m.checked && together(cx, m, &winner)).map(|m| (m.seq, m.me)).collect();
        v.sort_unstable_by_key(|k| k.0);
        v.into_iter().map(|k| k.1).collect()
    };
    set_each(cx, d, &off, false);
}

// ---- the control's side ----------------------------------------------------

/// Said once the control has been built, and again whenever its `checked`,
/// `autoExclusive` or `group` changes. `me` identifies it here and is the item it
/// contributes, whose parent decides who its siblings are; `set` is how the registry
/// unchecks it.
pub fn check_sync(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, set: Fire, checked: bool, auto_exclusive: bool, group: Option<ItemId>) {
    let found = cx.checks.members.get(&me).copied();
    if !auto_exclusive && group.is_none() {
        if found.is_some() {
            check_leave(cx, d, me);
        }
        return;
    }
    let was = match found {
        Some(m) => {
            cx.checks.unindex(&m);
            m
        }
        None => {
            cx.checks.seq += 1;
            Member { me, set, group: None, auto_exclusive: false, checked: false, seq: cx.checks.seq }
        }
    };
    let was_group = was.group;
    let turned_on = checked && !was.checked;

    let m = Member { me, set, group, auto_exclusive, checked, seq: was.seq };
    cx.checks.members.insert(me, m);
    cx.checks.index(&m);

    if turned_on {
        only(cx, d, m);
    }
    if was_group != group {
        refresh(cx, d, was_group);
    }
    refresh(cx, d, group);
}

/// Said when the control is clicked, whether or not `checked` changed: it is what a
/// group's `clicked` reports.
pub fn check_clicked(cx: &mut Cx, d: Dispatch<'_>, me: ItemId) {
    let Some(m) = cx.checks.members.get(&me).copied() else { return };
    if let Some(g) = find_group(cx, m.group) {
        call(cx, d, Some(g.clicked), Call::new().item(Some(me)));
    }
}

/// Whether a tap must leave the control checked: it is checked and answers for an
/// exclusive set -- an exclusive ButtonGroup, or `autoExclusive` with no group -- which
/// keeps one on. AbstractButton::nextCheckState, which only toggles a button that is
/// not the set's checked one.
pub fn check_locked(cx: &Cx, me: ItemId) -> bool {
    let Some(m) = cx.checks.members.get(&me) else { return false };
    if !m.checked {
        return false;
    }
    match find_group(cx, m.group) {
        Some(g) => g.exclusive,
        None => m.auto_exclusive,
    }
}

/// Whether the control that is `other` is one of the same exclusive set as `me` -- the
/// members of its exclusive ButtonGroup, or its `autoExclusive` siblings: where an arrow
/// key on one of a set may go.
pub fn check_peer(cx: &Cx, me: ItemId, other: ItemId) -> bool {
    let Some(m) = cx.checks.members.get(&me) else { return false };
    let exclusive = match find_group(cx, m.group) {
        Some(g) => g.exclusive,
        None => m.auto_exclusive,
    };
    if !exclusive {
        return false;
    }
    cx.checks.members.get(&other).is_some_and(|o| together(cx, m, o))
}

/// The checked member of the exclusive set `me` is one of, when `me` is not it; none
/// with none checked, or for what is in no such set: where Tab comes into a set
/// (focus.rs tab_move_sets, DIL's focus::set_tab_sets).
pub fn check_set_checked(cx: &Cx, me: ItemId) -> Option<ItemId> {
    let m = cx.checks.members.get(&me)?;
    let exclusive = match find_group(cx, m.group) {
        Some(g) => g.exclusive,
        None => m.auto_exclusive,
    };
    if m.checked || !exclusive {
        return None;
    }
    cx.checks.members.values().find(|o| o.checked && together(cx, m, o)).map(|o| o.me)
}

pub fn check_leave(cx: &mut Cx, d: Dispatch<'_>, me: ItemId) {
    let Some(m) = cx.checks.members.remove(&me) else { return };
    cx.checks.unindex(&m);
    refresh(cx, d, m.group);
}

// ---- the group's side ------------------------------------------------------

/// A ButtonGroup says how to write what it shows. `set_button` takes the handle of the
/// checked control (none for none), `set_state` takes 0 unchecked, 1 partially checked, 2
/// checked, and `clicked` is given whichever control was clicked. An exclusive group that
/// finds several of its members on -- they joined before it did, or it has just become
/// exclusive -- keeps the last of them on and turns the rest off.
pub fn group_sync(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, set_button: Fire, set_state: Fire, clicked: Fire, exclusive: bool) {
    let g = Group { me, set_button, set_state, clicked, exclusive };
    match cx.checks.groups.iter_mut().rfind(|x| x.me == me) {
        Some(found) => *found = g,
        None => cx.checks.groups.push(g),
    }
    let h = Some(me);
    // Members that joined before the group did -- checked while there was no group to
    // answer to, so only() let them be -- or a group just turned exclusive: one stays on,
    // the last one checked (the last to join with `checked`), as ButtonGroup leaves
    // the last button that checked itself (controls review 24).
    if exclusive {
        let mut on = cx.checks.list_of(h, true);
        if on.len() > 1 {
            on.pop(); // the winner
            set_each(cx, d, &on, false);
        }
    }
    refresh(cx, d, h);
}

pub fn group_leave(cx: &mut Cx, me: ItemId) {
    if let Some(i) = cx.checks.groups.iter().position(|g| g.me == me) {
        cx.checks.groups.remove(i);
    }
}

/// `group.checkState` written: setCheckState. In a group that is not exclusive, 2
/// checks every control and 0 unchecks them; 1, an exclusive group, or the state the
/// group already shows (its own write, from what its controls say) changes nothing.
pub fn group_write_state(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, state: i32) {
    let Some(g) = cx.checks.groups.iter().rfind(|g| g.me == me).copied() else { return };
    let h = Some(me);
    if cx.checks.state_of(h).0 == state {
        return;
    }
    // As setting checkState: Unchecked turns every control off -- the checked one of an
    // exclusive group too (it did nothing there) -- and Checked turns all of a group that
    // is not exclusive on. Anything else cannot be: the property goes back to what the
    // controls say, where it used to keep the number written and read "none" over a
    // checked control from then on.
    if state == 0 || (state == 2 && !g.exclusive) {
        group_check_all(cx, d, me, state == 2);
    } else {
        refresh(cx, d, h);
    }
}

/// `group.checkAll()` and friends: set every control of a group. Checking all of an
/// exclusive group does nothing, as writing its checkState does not.
pub fn group_check_all(cx: &mut Cx, d: Dispatch<'_>, me: ItemId, on: bool) {
    let Some(g) = cx.checks.groups.iter().rfind(|g| g.me == me).copied() else { return };
    // An exclusive group keeps one on: checking them all is refused, as writing
    // checkState = Dil.Checked is (group_write_state). set_each() marks each member before
    // its setter runs, so the onCheckedChanged round through check_sync would never see a
    // "turned on" and uncheck the rest: every member stayed on (controls review 24).
    if on && g.exclusive {
        return;
    }
    let h = Some(me);
    let turn: Vec<ItemId> = cx.checks.list_of(h, false).into_iter().filter(|m| cx.checks.members.get(m).is_some_and(|x| x.checked != on)).collect();
    // Refreshed once, when all are set: each member's own check_sync would have refreshed
    // the group -- its button and state, and their bindings -- once a member.
    let was = cx.checks.batch;
    cx.checks.batch = h;
    set_each(cx, d, &turn, on);
    cx.checks.batch = was;
    refresh(cx, d, h);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::CALL_BASE;
    use crate::input::Args;

    /// A screen of checkables by hand: what each control's `set` and each group's hooks
    /// were called with, and the `checked` each control then tells the registry again, as
    /// its onCheckedChanged does.
    struct Rig {
        cx: Cx,
        said: Vec<String>,
    }

    fn fire_of(n: u32, which: u32) -> Fire {
        Fire { owner: n, index: CALL_BASE + which }
    }

    impl Rig {
        fn new() -> Rig {
            Rig { cx: Cx::manual(), said: Vec::new() }
        }

        fn item(&mut self, parent: Option<ItemId>) -> ItemId {
            let it = self.cx.tree.create(crate::item::Kind::Item(Default::default()));
            if let Some(p) = parent {
                self.cx.tree.add(p, it);
            }
            it
        }

        /// Runs `f` with a dispatcher that records what the registry calls.
        fn run(&mut self, f: impl FnOnce(&mut Cx, Dispatch<'_>)) {
            let mut calls: Vec<(Fire, Call)> = Vec::new();
            f(&mut self.cx, &mut |_cx, fr, args| {
                if let Args::Call(a) = args {
                    calls.push((fr, (**a).clone()));
                }
            });
            for (fr, a) in calls {
                self.said.push(format!("{}.{}({}{})", fr.owner, fr.index - CALL_BASE, a.n[0], if a.item.is_some() { " item" } else { "" }));
            }
        }
    }

    #[test]
    fn auto_exclusive_siblings_keep_one_on() {
        let mut r = Rig::new();
        let row = r.item(None);
        let (a, b, c) = (r.item(Some(row)), r.item(Some(row)), r.item(Some(row)));
        r.run(|cx, d| {
            check_sync(cx, d, a, fire_of(1, 0), true, true, None);
            check_sync(cx, d, b, fire_of(2, 0), false, true, None);
            check_sync(cx, d, c, fire_of(3, 0), false, true, None);
        });
        assert!(r.said.is_empty());
        assert!(check_locked(&r.cx, a) && !check_locked(&r.cx, b));
        // b turns on: a is told to turn off
        r.run(|cx, d| check_sync(cx, d, b, fire_of(2, 0), true, true, None));
        assert_eq!(r.said, ["1.0(0)"]);
        // a control elsewhere is no sibling
        let other = r.item(None);
        r.said.clear();
        r.run(|cx, d| check_sync(cx, d, other, fire_of(4, 0), true, true, None));
        assert!(r.said.is_empty());
        // a control that is neither exclusive nor in a group is not kept
        r.run(|cx, d| check_sync(cx, d, c, fire_of(3, 0), false, false, None));
        assert!(!r.cx.checks.members.contains_key(&c));
    }

    #[test]
    fn a_group_shows_its_state_and_button() {
        let mut r = Rig::new();
        let g = r.item(None);
        let (a, b) = (r.item(None), r.item(None));
        r.run(|cx, d| group_sync(cx, d, g, fire_of(9, 0), fire_of(9, 1), fire_of(9, 2), false));
        assert_eq!(r.said, ["9.0(0)", "9.1(0)"]);
        r.said.clear();
        r.run(|cx, d| {
            check_sync(cx, d, a, fire_of(1, 0), true, false, Some(g));
            check_sync(cx, d, b, fire_of(2, 0), false, false, Some(g));
        });
        // a joined checked: all of one; then b joined: some
        assert_eq!(r.said, ["9.0(0 item)", "9.1(2)", "9.0(0 item)", "9.1(1)"]);
        r.said.clear();
        r.run(|cx, d| check_clicked(cx, d, b));
        assert_eq!(r.said, ["9.2(0 item)"]);
        // check all: b is set, and the group refreshed once
        r.said.clear();
        r.run(|cx, d| group_check_all(cx, d, g, true));
        assert_eq!(r.said, ["2.0(1)", "9.0(0 item)", "9.1(2)"]);
        // the state the group already shows, written back, changes nothing
        r.said.clear();
        r.run(|cx, d| group_write_state(cx, d, g, 2));
        assert!(r.said.is_empty());
        r.run(|cx, d| group_write_state(cx, d, g, 0));
        assert_eq!(r.said, ["1.0(0)", "2.0(0)", "9.0(0)", "9.1(0)"]);
    }

    #[test]
    fn a_group_turned_exclusive_keeps_the_last_checked() {
        let mut r = Rig::new();
        let g = r.item(None);
        let (a, b) = (r.item(None), r.item(None));
        r.run(|cx, d| {
            check_sync(cx, d, a, fire_of(1, 0), true, false, Some(g));
            check_sync(cx, d, b, fire_of(2, 0), true, false, Some(g));
        });
        assert!(r.said.is_empty()); // no group yet: nobody to tell
        r.run(|cx, d| group_sync(cx, d, g, fire_of(9, 0), fire_of(9, 1), fire_of(9, 2), true));
        assert_eq!(r.said, ["1.0(0)", "9.0(0 item)", "9.1(1)"]);
        assert!(check_locked(&r.cx, b));
        // checking all of an exclusive group is refused
        r.said.clear();
        r.run(|cx, d| group_check_all(cx, d, g, true));
        assert!(r.said.is_empty());
        // a member that leaves: the group says so
        r.run(|cx, d| check_leave(cx, d, b));
        assert_eq!(r.said, ["9.0(0)", "9.1(0)"]);
        group_leave(&mut r.cx, g);
        assert!(find_group(&r.cx, Some(g)).is_none());
    }
}
