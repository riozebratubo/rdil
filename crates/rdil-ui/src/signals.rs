//! A signal on its way to its listeners, the same type for every generated file (D50): a
//! global's emit, or an emit with `connect()`ed functions, walks from the root down the
//! components, which may come from several .dil files.

use std::any::Any;

/// Which signal, and with what. The id is made from the declaring names, so the file that
/// emits and the file that hears agree on it without knowing each other.
pub struct Signal {
    pub id: u64,
    args: Box<dyn Any>,
}

impl Signal {
    pub fn new<A: Any>(id: u64, args: A) -> Signal {
        Signal { id, args: Box::new(args) }
    }

    /// The arguments, when this is signal `id` and they are of that shape.
    pub fn args<A: Any>(&self, id: u64) -> Option<&A> {
        if self.id == id { self.args.downcast_ref() } else { None }
    }

    /// The arguments back, when they are of that shape: what the sender of a call that
    /// is answered through them reads when the walk is over (call.rs).
    pub fn into_args<A: Any>(self) -> Option<A> {
        self.args.downcast::<A>().ok().map(|b| *b)
    }
}

/// The running components below one, down to the emitter: they cannot be reached through
/// their handles while they run, so they go along -- each with its place in the component
/// store, by which the walk lends it to the store while it visits the others (D66), so a
/// walk started inside one of those reaches it too.
pub enum Path<'a> {
    Top,
    At(&'a mut dyn Any, Option<rdil_core::arena::Idx<()>>, Box<Path<'a>>),
}

impl<'a> Path<'a> {
    /// `below`, one component further up.
    #[inline(never)]
    pub fn through(from: &'a mut dyn Any, me: Option<rdil_core::arena::Idx<()>>, below: Path<'a>) -> Path<'a> {
        Path::At(from, me, Box::new(below))
    }
}

/// Runs `f` with the head of `below` lent to the component store (D66), when it has one and
/// knows its place; `f` alone otherwise.
#[inline(never)]
pub fn lend_head(cx: &mut crate::Cx, below: &mut Path<'_>, f: &mut dyn FnMut(&mut crate::Cx)) {
    match below {
        Path::At(k, Some(id), _) => rdil_core::entity::lend_any(cx, *id, &mut **k, f),
        _ => f(cx),
    }
}

/// Runs `f` with every running component of `below` that knows its place lent to the
/// component store (D66): what a holder's own handlers run in, after the walk went down
/// its path. A handler that emits again (a global answered from the handler of another,
/// An app's pane handshake) starts at the top, and that walk reaches them all.
pub fn lend_path(cx: &mut crate::Cx, below: &mut Path<'_>, f: &mut dyn FnMut(&mut crate::Cx)) {
    match below {
        Path::At(k, Some(id), rest) => rdil_core::entity::lend_any(cx, *id, &mut **k, |cx| lend_path(cx, rest, f)),
        Path::At(_, None, rest) => lend_path(cx, rest, f),
        Path::Top => f(cx),
    }
}

// ---- Rust listening to a .dil signal (DIL's `<name>_signal().connect()`, D82) ----

/// Whose signal a Rust listener hears: a component's (its owner number, and the signal's
/// place among its own), or a global's (the signal's id).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListenKey {
    Component(u32, u32),
    Global(u64),
}

pub use rdil_core::signal::Connection;

type Heard = rdil_core::signal::Signal<crate::Cx, Box<dyn Any>>;

/// What Rust connected to the .dil's signals, kept on the context by key: nothing is kept
/// in a component for it, so a component nobody listens to costs nothing.
#[derive(Default)]
pub struct RustListeners {
    map: std::collections::HashMap<ListenKey, Heard>,
}

/// Connects `f` to the signal `key` names, heard beside the .dil handlers, until the
/// connection is disconnected or the component goes. `A` is the tuple the signal carries.
pub fn listen<A: Any>(cx: &mut crate::Cx, key: ListenKey, mut f: impl FnMut(&mut crate::Cx, &A) + 'static) -> Connection {
    cx.rust_listeners.map.entry(key).or_default().connect(move |cx, a: &Box<dyn Any>| {
        if let Some(a) = a.downcast_ref::<A>() {
            f(cx, a);
        }
    })
}

/// Whether anything listens to `key`: the emitter makes the arguments only then.
pub fn wants(cx: &crate::Cx, key: ListenKey) -> bool {
    !cx.rust_listeners.map.is_empty() && cx.rust_listeners.map.contains_key(&key)
}

/// Calls what listens to `key` with `args`. A listener may connect or disconnect others,
/// and emit again: the listeners are taken out while they run and put back after, with
/// any connected meanwhile.
pub fn hear(cx: &mut crate::Cx, key: ListenKey, args: Box<dyn Any>) {
    let Some(mut s) = cx.rust_listeners.map.remove(&key) else { return };
    s.emit(cx, &args);
    if let Some(newer) = cx.rust_listeners.map.remove(&key) {
        s.append(newer);
    }
    if s.connected() {
        cx.rust_listeners.map.insert(key, s);
    }
}

/// [`hear`] for a signal that carries nothing, when something listened as it was emitted.
#[inline(never)]
pub fn hear_plain(cx: &mut crate::Cx, wanted: bool, key: ListenKey) {
    if wanted {
        hear(cx, key, Box::new(()));
    }
}

/// A component's signal that carries nothing, to each function connected to it: `tell` walks it
/// up from the sender, as the signal `id` says who hears and who sent it.
#[inline(never)]
pub fn tell_connected(cx: &mut crate::Cx, sender: crate::item::ItemId, signal: u32, id: u64, tell: &mut dyn FnMut(&mut crate::Cx, &Signal)) {
    for (to, func) in cx.tree.connected(sender, signal) {
        tell(cx, &Signal::new::<(u32, u32, Option<crate::item::ItemId>)>(id, (to, func, Some(sender))));
    }
}

/// A global's signal, heard by the .dil already: now Rust's listeners, with the arguments
/// it carries.
pub fn hear_global(cx: &mut crate::Cx, e: Signal) {
    let key = ListenKey::Global(e.id);
    if wants(cx, key) {
        hear(cx, key, e.args);
    }
}

/// A component going: what listened to its signals goes too (its connections then say so).
pub fn forget_owner(cx: &mut crate::Cx, owner: u32) {
    if cx.rust_listeners.map.is_empty() {
        return;
    }
    cx.rust_listeners.map.retain(|k, s| {
        let keep = !matches!(k, ListenKey::Component(o, _) if *o == owner);
        if !keep {
            s.disconnect_all();
        }
        keep
    });
}
