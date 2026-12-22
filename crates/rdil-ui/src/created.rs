//! Handles, and what is created while running (dil_created.cpp).
//!
//! A handle is an instance's root [`ItemId`] (DECISIONS D42): generational already, so one
//! kept past its instance reaches nothing -- reads give defaults and writes do nothing. The
//! tree keeps what is rooted at it: the component's typed handle, and whether a [`Created`]
//! list owns it.
//!
//! A `Created` is what one component made into its containers. It drives them each frame
//! through [`Instance`], which generated components implement, and destroys what was asked
//! to go at the end of the frame, so a handler running in one never sees it vanish.

use crate::Cx;
use crate::input::{Args, Fire};
use crate::item::{ItemId, Tree};
use crate::values::Ctx;
use rdil_core::Handle;
use std::any::Any;
use std::rc::Rc;

/// A component as its holder drives it without knowing its type.
pub trait Instance: 'static {
    fn dil_root(&self) -> ItemId;
    fn dil_sync(&mut self, cx: &mut Cx, c: &Ctx, hidden: bool);
    fn dil_flush(&mut self, cx: &mut Cx, c: &Ctx, level: usize) -> bool;
    fn dil_poll(&mut self, cx: &mut Cx, c: &Ctx) -> bool;
    fn dil_waiting(&self, cx: &Cx) -> bool;
    fn dil_moved(&mut self, _cx: &mut Cx) -> bool {
        false
    }
    fn dil_changed(&mut self, cx: &mut Cx, c: &Ctx);
    fn dil_step(&mut self, cx: &mut Cx, c: &Ctx) -> bool;
    fn dil_fire(&mut self, cx: &mut Cx, c: &Ctx, f: Fire, args: &mut Args) -> bool;
    /// Component.onDestruction
    fn dil_destroyed(&mut self, cx: &mut Cx, c: &Ctx);
    /// What it made goes, before it leaves the store.
    fn dil_take_apart(&mut self, cx: &mut Cx);
    /// Its root is in the overlay (a Window, a Popup): created into a container it is not
    /// one of the container's children, only written there (DIL's dil_in_overlay_).
    fn dil_in_overlay(&self) -> bool {
        false
    }
}

/// Whether a held component has anything to recompute: one copy a component type.
#[inline(never)]
pub fn waiting<T: Instance>(h: Handle<T>, cx: &Cx) -> bool {
    h.read(cx).is_some_and(|k| k.dil_waiting(cx))
}

/// Whether geometry a held component reads moved: one copy a component type.
#[inline(never)]
pub fn moved<T: Instance>(h: Handle<T>, cx: &mut Cx) -> bool {
    let mut m = false;
    h.update_dyn(cx, &mut |k, cx| m = k.dil_moved(cx));
    m
}

/// [`Instance`] through a handle in the component store.
trait Driven {
    fn sync(&self, cx: &mut Cx, c: &Ctx, hidden: bool);
    fn flush(&self, cx: &mut Cx, c: &Ctx, level: usize) -> bool;
    fn poll(&self, cx: &mut Cx, c: &Ctx) -> bool;
    fn waiting(&self, cx: &Cx) -> bool;
    fn changed(&self, cx: &mut Cx, c: &Ctx);
    fn step(&self, cx: &mut Cx, c: &Ctx) -> bool;
    fn fire(&self, cx: &mut Cx, c: &Ctx, f: Fire, args: &mut Args) -> bool;
    fn drop_component(&self, cx: &mut Cx);
    fn destroyed(&self, cx: &mut Cx, c: &Ctx);
}

impl<T: Instance> Driven for Handle<T> {
    fn sync(&self, cx: &mut Cx, c: &Ctx, hidden: bool) {
        self.try_update(cx, |k, cx| k.dil_sync(cx, c, hidden));
    }
    fn flush(&self, cx: &mut Cx, c: &Ctx, level: usize) -> bool {
        self.try_update(cx, |k, cx| k.dil_flush(cx, c, level)).unwrap_or(false)
    }
    fn poll(&self, cx: &mut Cx, c: &Ctx) -> bool {
        self.try_update(cx, |k, cx| k.dil_poll(cx, c)).unwrap_or(false)
    }
    fn waiting(&self, cx: &Cx) -> bool {
        self.read(cx).is_some_and(|k| k.dil_waiting(cx))
    }
    fn changed(&self, cx: &mut Cx, c: &Ctx) {
        self.try_update(cx, |k, cx| k.dil_changed(cx, c));
    }
    fn step(&self, cx: &mut Cx, c: &Ctx) -> bool {
        self.try_update(cx, |k, cx| k.dil_step(cx, c)).unwrap_or(false)
    }
    fn fire(&self, cx: &mut Cx, c: &Ctx, f: Fire, args: &mut Args) -> bool {
        self.try_update(cx, |k, cx| k.dil_fire(cx, c, f, args)).unwrap_or(false)
    }
    fn drop_component(&self, cx: &mut Cx) {
        self.remove(cx);
    }
    fn destroyed(&self, cx: &mut Cx, c: &Ctx) {
        self.try_update(cx, |k, cx| k.dil_destroyed(cx, c));
    }
}

/// A row of the creator's own: nothing to drive from here.
struct Row;

impl Driven for Row {
    fn sync(&self, _: &mut Cx, _: &Ctx, _: bool) {}
    fn flush(&self, _: &mut Cx, _: &Ctx, _: usize) -> bool {
        false
    }
    fn poll(&self, _: &mut Cx, _: &Ctx) -> bool {
        false
    }
    fn waiting(&self, _: &Cx) -> bool {
        false
    }
    fn changed(&self, _: &mut Cx, _: &Ctx) {}
    fn step(&self, _: &mut Cx, _: &Ctx) -> bool {
        false
    }
    fn fire(&self, _: &mut Cx, _: &Ctx, _: Fire, _: &mut Args) -> bool {
        false
    }
    fn drop_component(&self, _: &mut Cx) {}
    fn destroyed(&self, _: &mut Cx, _: &Ctx) {}
}

/// What is rooted at an item.
pub(crate) struct Rooted {
    /// the component's `Handle<T>`
    handle: Box<dyn Any>,
    /// asked to go: its list drops it at the end of the frame
    pub(crate) dying: bool,
    /// the list that owns it
    owner: u32,
    /// ...which another takes it over with
    driven: Rc<dyn Driven>,
}

impl std::fmt::Debug for Rooted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Rooted(list {}{})", self.owner, if self.dying { ", dying" } else { "" })
    }
}

/// One `sender.signal.connect(function)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Connected {
    sender: ItemId,
    signal: u32,
    /// the receiving component's owner number, and which of its functions
    to: u32,
    func: u32,
}

impl Tree {
    /// Once per (sender, signal, receiver, function); a sender that is gone connects
    /// nothing.
    pub fn connect_signal(&mut self, sender: Option<ItemId>, signal: u32, to: u32, func: u32) {
        let Some(sender) = sender.filter(|&s| self.get(s).is_some()) else { return };
        let k = Connected { sender, signal, to, func };
        if !self.connections.contains(&k) {
            self.connections.push(k);
        }
    }

    pub fn disconnect_signal(&mut self, sender: Option<ItemId>, signal: u32, to: u32, func: u32) {
        let Some(sender) = sender else { return };
        self.connections.retain(|&k| k != Connected { sender, signal, to, func });
    }

    /// ...and of a global's signal: (signal, receiver, function), once each.
    pub fn connect_global(&mut self, signal: u32, to: u32, func: u32) {
        if !self.global_connections.contains(&(signal, to, func)) {
            self.global_connections.push((signal, to, func));
        }
    }

    pub fn disconnect_global(&mut self, signal: u32, to: u32, func: u32) {
        self.global_connections.retain(|&k| k != (signal, to, func));
    }

    /// The receiver's functions connected to it, in the order connected.
    pub fn global_connected(&self, signal: u32, to: u32) -> Vec<u32> {
        self.global_connections.iter().filter(|k| k.0 == signal && k.1 == to).map(|k| k.2).collect()
    }

    /// A sender going away takes its connections.
    pub(crate) fn forget_connections(&mut self, id: ItemId) {
        if !self.connections.is_empty() {
            self.connections.retain(|k| k.sender != id);
        }
    }

    /// What is connected when the signal is emitted is what hears it: (receiver, function),
    /// in the order connected.
    pub fn connected(&self, sender: ItemId, signal: u32) -> Vec<(u32, u32)> {
        self.connections.iter().filter(|k| k.sender == sender && k.signal == signal).map(|k| (k.to, k.func)).collect()
    }

    /// The component of type `T` a handle names, when it names one still.
    pub fn instance<T: 'static>(&self, h: Option<ItemId>) -> Option<Handle<T>> {
        self.rooted.get(&h?).and_then(|r| r.handle.downcast_ref::<Handle<T>>()).copied()
    }

    /// An instance written in the tree, asked for as a handle: findable by its root from
    /// then on. No list owns it, so destroy() is not for it.
    pub fn name_instance<T: 'static>(&mut self, root: ItemId, h: Handle<T>) {
        self.rooted.or_insert_with(root, || Rooted { handle: Box::new(h), dying: false, owner: 0, driven: Rc::new(Row) });
    }

    /// `h.valid`
    /// Instances created while running and not on their way out (what DIL's pools count
    /// as made and not yet dropped; a test's measure).
    pub fn created_count(&self) -> usize {
        self.rooted.values().filter(|r| !r.dying && r.owner != 0).count()
    }

    pub fn valid_handle(&self, h: Option<ItemId>) -> bool {
        h.is_some_and(|i| self.get(i).is_some())
    }

    /// `h.destroy()`: gone from its container at once, destroyed at the end of the frame.
    /// What no [`Created`] list owns is not the handle's to destroy.
    pub fn destroy_instance(&mut self, h: Option<ItemId>) {
        let Some(it) = h else { return };
        let Some(r) = self.rooted.get_mut(&it) else { return };
        if r.dying || r.owner == 0 {
            return;
        }
        r.dying = true;
        self.take_out(it);
        self.want_next_frame();
    }

    /// Out of the child list it is in.
    pub(crate) fn take_out(&mut self, it: ItemId) {
        let Some(parent) = self.get(it).and_then(|n| n.parent) else { return };
        if let Some(kids) = self.get_mut(parent).and_then(|n| n.kids_mut()) {
            rdil_core::vecmap::remove_all(kids, it);
        }
        if let Some(n) = self.get_mut(it) {
            n.parent = None;
        }
        self.relayout(parent);
    }

    /// An item and everything it holds.
    fn destroy_subtree(&mut self, it: ItemId) {
        while let Some(k) = self.child_at(it, 0) {
            self.destroy_subtree(k);
        }
        self.destroy(it);
    }
}

#[derive(Clone)]
struct Entry {
    driven: Rc<dyn Driven>,
    root: ItemId,
    /// the container it was created into
    container: ItemId,
    /// its onDestruction has run (the creator told it, as its holder)
    told: bool,
}

/// What a component created into its containers, and owns.
#[derive(Default)]
pub struct Created {
    /// what tells it from other lists; 0 until it owns something
    id: u32,
    items: Vec<Entry>,
    /// (container, a number that moves whenever what was created into it changes)
    revs: Vec<(ItemId, u32)>,
}

impl std::fmt::Debug for Created {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Created({})", self.items.len())
    }
}

impl Created {
    fn bump(&mut self, container: ItemId) {
        match self.revs.iter_mut().find(|r| r.0 == container) {
            Some(r) => r.1 += 1,
            None => self.revs.push((container, 1)),
        }
    }

    pub fn revision(&self, container: ItemId) -> u32 {
        self.revs.iter().find(|r| r.0 == container).map_or(0, |r| r.1)
    }

    /// `h`'s component joins `container` at `index` among its children (at the end when
    /// negative or past it). Attached to the frame at once, so the handler that made it can
    /// use it straight away.
    pub fn add<T: Instance>(&mut self, cx: &mut Cx, c: &Ctx, h: Handle<T>, container: ItemId, index: i32) -> Option<ItemId> {
        let (root, overlay) = h.read(cx).map(|k| (k.dil_root(), k.dil_in_overlay()))?;
        let driven: Rc<dyn Driven> = Rc::new(h);
        let owner = self.own_id(cx);
        cx.tree.rooted.insert(root, Rooted { handle: Box::new(h), dying: false, owner, driven: driven.clone() });
        self.items.push(Entry { driven, root, container, told: false });
        if overlay {
            // in no child list: the container neither places nor paints it, and only
            // remembers being written there
            cx.tree.set_overlay_parent(root, Some(container));
            self.bump(container);
        } else {
            self.put_in(&mut cx.tree, root, container, index);
        }
        h.try_update(cx, |k, cx| k.dil_sync(cx, c, false));
        cx.tree.want_next_frame();
        Some(root)
    }

    /// One of these, driven through its own [`Instance`] -- what its creator's typed walk
    /// does not know: a component a Host's document made (DYNAMIC), which no file of the
    /// creator names. What it emits reaches no holder (its handlers are the document's,
    /// heard through reflection). False: not one of these, or the walk was not its.
    pub fn drive_root(&mut self, cx: &mut Cx, c: &Ctx, root: ItemId, w: &mut crate::generated::Walk<'_>) -> bool {
        use crate::generated::Walk;
        let Some(d) = self.items.iter().find(|e| e.root == root).map(|e| e.driven.clone()) else { return false };
        match w {
            Walk::Sync(hidden) => {
                d.sync(cx, c, *hidden);
                false
            }
            Walk::Flush(level) => d.flush(cx, c, *level),
            Walk::Changed => {
                d.changed(cx, c);
                false
            }
            Walk::Poll => d.poll(cx, c),
            Walk::Step => d.step(cx, c),
            Walk::Fire(f, args) => d.fire(cx, c, *f, args),
            Walk::Later | Walk::Heard(_) | Walk::Gone => false,
        }
    }

    /// A copy of an inline Component, rooted at `root`: a row of its creator's, which
    /// drives it, listed here for what `valid`, `destroy()`, `count` and `children` ask.
    pub fn add_row(&mut self, cx: &mut Cx, root: ItemId, container: ItemId, index: i32) {
        let driven: Rc<dyn Driven> = Rc::new(Row);
        let owner = self.own_id(cx);
        cx.tree.rooted.insert(root, Rooted { handle: Box::new(()), dying: false, owner, driven: driven.clone() });
        self.items.push(Entry { driven, root, container, told: false });
        self.put_in(&mut cx.tree, root, container, index);
        cx.tree.want_next_frame();
    }

    fn own_id(&mut self, cx: &mut Cx) -> u32 {
        if self.id == 0 {
            self.id = cx.tree.new_owner();
        }
        self.id
    }

    fn put_in(&mut self, tree: &mut Tree, root: ItemId, container: ItemId, index: i32) {
        tree.add(container, root);
        // at `index` among what was there (at the end when negative or past it), in whatever
        // kind of container: a layout or a positioner as well as an Item
        if let Some(kids) = tree.get_mut(container).and_then(|n| n.kids_mut())
            && index >= 0
            && (index as usize) + 1 < kids.len()
            && kids.last() == Some(&root)
        {
            kids.pop();
            kids.insert(index as usize, root);
        }
        self.bump(container);
    }

    /// `card.parent = board`: into `container`, owned by this list from now on.
    pub fn adopt(&mut self, cx: &mut Cx, h: Option<ItemId>, container: ItemId, index: i32) {
        let Some(root) = h else { return };
        let owner = self.own_id(cx);
        // a container inside the instance would make the tree a loop
        let mut at = Some(container);
        for _ in 0..4096 {
            let Some(p) = at else { break };
            if p == root {
                eprintln!("dil: .parent: that container is inside it already; it stays where it is");
                return;
            }
            at = cx.tree.get(p).and_then(|n| n.parent);
        }
        let Some(r) = cx.tree.rooted.get_mut(&root).filter(|r| !r.dying) else { return };
        r.owner = owner;
        let driven = r.driven.clone();
        if let Some(i) = self.items.iter().position(|e| e.root == root) {
            let e = self.items.remove(i);
            self.bump(e.container);
        }
        cx.tree.take_out(root);
        self.items.push(Entry { driven, root, container, told: false });
        self.put_in(&mut cx.tree, root, container, index);
        cx.tree.want_next_frame();
    }

    /// Whether the entry is still this list's and not on its way out.
    fn holds(&self, tree: &Tree, e: &Entry) -> bool {
        tree.rooted.get(&e.root).is_some_and(|r| !r.dying && r.owner == self.id)
    }

    fn living<'a>(&'a self, tree: &'a Tree) -> impl Iterator<Item = &'a Entry> {
        self.items.iter().filter(move |e| self.holds(tree, e))
    }

    /// `board.count`
    pub fn count(&self, tree: &Tree, container: ItemId) -> i32 {
        self.living(tree).filter(|e| e.container == container).count() as i32
    }

    /// `board.children`, in the order the container holds them.
    pub fn children(&self, tree: &Tree, container: ItemId) -> Vec<Option<ItemId>> {
        (0..tree.child_count(container))
            .filter_map(|i| tree.child_at(container, i))
            .filter(|&k| self.living(tree).any(|e| e.root == k))
            .map(Some)
            .collect()
    }

    /// Destroys what destroy() marked.
    fn reap(&mut self, cx: &mut Cx, c: &Ctx) {
        let mut i = 0;
        while i < self.items.len() {
            if self.holds(&cx.tree, &self.items[i]) {
                i += 1;
                continue;
            }
            let e = self.items.remove(i);
            self.bump(e.container);
            // another list's now: only let go of
            if cx.tree.rooted.get(&e.root).is_some_and(|r| r.owner != self.id) {
                continue;
            }
            if !e.told {
                e.driven.destroyed(cx, c);
            }
            cx.tree.rooted.remove(&e.root);
            e.driven.drop_component(cx);
            cx.tree.destroy_subtree(e.root);
        }
    }

    /// A container destroyed or a child destroyed since the last frame is noticed here
    /// too: the count a binding reads moves.
    fn note_dying(&mut self, tree: &Tree) {
        let gone: Vec<ItemId> = self.items.iter().filter(|e| !self.holds(tree, e)).map(|e| e.container).collect();
        for c in gone {
            self.bump(c);
        }
    }

    /// The `i`th entry: None past the end, Some(None) for one that is going or has moved.
    /// How the creator drives what it made with its own typed calls.
    pub fn at(&self, tree: &Tree, i: usize) -> Option<Option<ItemId>> {
        self.items.get(i).map(|e| self.holds(tree, e).then_some(e.root))
    }

    /// The next of this list's that is on its way out and has not run its onDestruction:
    /// marked as told, for the creator to run it.
    pub fn next_gone(&mut self, tree: &Tree) -> Option<ItemId> {
        let id = self.id;
        let e = self.items.iter_mut().find(|e| !e.told && tree.rooted.get(&e.root).is_some_and(|r| r.dying && r.owner == id))?;
        e.told = true;
        Some(e.root)
    }

    /// Whether `root` is one of this list's.
    pub fn holds_root(&self, tree: &Tree, root: ItemId) -> bool {
        self.items.iter().any(|e| e.root == root && self.holds(tree, e))
    }

    // ---- each frame ----
    //
    // By index, re-reading the length: what runs may create into this very list.

    fn each(&mut self, cx: &mut Cx, mut f: impl FnMut(&dyn Driven, &mut Cx) -> bool) -> bool {
        let mut any = false;
        let mut i = 0;
        while let Some(e) = self.items.get(i).cloned() {
            i += 1;
            if self.holds(&cx.tree, &e) {
                any |= f(&*e.driven, cx);
            }
        }
        any
    }

    pub fn sync(&mut self, cx: &mut Cx, c: &Ctx, hidden: bool) {
        self.note_dying(&cx.tree);
        self.reap(cx, c);
        self.each(cx, |d, cx| {
            d.sync(cx, c, hidden);
            false
        });
    }

    pub fn flush(&mut self, cx: &mut Cx, c: &Ctx, level: usize) -> bool {
        self.each(cx, |d, cx| d.flush(cx, c, level))
    }

    pub fn poll(&mut self, cx: &mut Cx, c: &Ctx) -> bool {
        self.each(cx, |d, cx| d.poll(cx, c))
    }

    pub fn pending(&self, cx: &Cx) -> bool {
        self.items.iter().any(|e| !self.holds(&cx.tree, e) || e.driven.waiting(cx))
    }

    pub fn run_changed(&mut self, cx: &mut Cx, c: &Ctx) {
        self.each(cx, |d, cx| {
            d.changed(cx, c);
            false
        });
    }

    pub fn step(&mut self, cx: &mut Cx, c: &Ctx) -> bool {
        self.each(cx, |d, cx| d.step(cx, c))
    }

    /// Nothing created into it, or all of it gone (DIL's `empty()`): only then may its
    /// creator rest.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// A handler fired in one of them.
    pub fn dispatch(&mut self, cx: &mut Cx, c: &Ctx, f: Fire, args: &mut Args) -> bool {
        let mut i = 0;
        while let Some(e) = self.items.get(i).cloned() {
            i += 1;
            if self.holds(&cx.tree, &e) && e.driven.fire(cx, c, f, args) {
                return true;
            }
        }
        false
    }
}
/// A held component taken apart and out of the store; one that is running, when its call
/// returns.
#[inline(never)]
pub fn take_apart<T: Instance>(cx: &mut Cx, h: Handle<T>) {
    let _ = h.update(cx, move |k, cx| {
        k.dil_take_apart(cx);
        h.remove(cx);
    });
}

/// A held component going with what holds it: told, then out of the store.
#[inline(never)]
pub fn destroy_held<T: Instance>(cx: &mut Cx, c: &Ctx, h: rdil_core::entity::Handle<T>) {
    h.try_update(cx, |k, cx| k.dil_destroyed(cx, c));
    h.remove(cx);
}

