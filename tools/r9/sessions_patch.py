"""R9 (D69): input sessions as DIL's -- Ctx.session, and the session-scoped input state
parked per session on the Tree. One-off patch, kept as the record of what changed."""
import pathlib, re
R = pathlib.Path(__file__).resolve().parents[2]

def sub(path, old, new, count=1):
    p = R / path
    s = p.read_text(encoding="utf-8")
    assert old in s, (path, old[:60])
    s = s.replace(old, new, count)
    p.write_text(s, encoding="utf-8")

# Ctx.session
sub("crates/rdil-ui/src/values.rs", """    /// seconds from some fixed point, on the same clock as dt
    pub time: f64,
}

impl Default for Ctx {
    fn default() -> Ctx {
        Ctx { scale: 1.0, dt: 0.0, bounds: Rect::default(), px: 1.0, time: 0.0 }
    }
}""", """    /// seconds from some fixed point, on the same clock as dt
    pub time: f64,
    /// The input session these frames run with (DIL's Ctx::session, D69): a window of its
    /// own has one, and build() drains its queue. 0 is the screen's own.
    pub session: SessionId,
}

/// A window's input session (DIL's input::Session): its queue, its key results, the
/// modifiers held, where its pointer hovers, its cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u32);

impl SessionId {
    /// the screen's own
    pub const MAIN: SessionId = SessionId(0);
}

impl Default for Ctx {
    fn default() -> Ctx {
        Ctx { scale: 1.0, dt: 0.0, bounds: Rect::default(), px: 1.0, time: 0.0, session: SessionId::MAIN }
    }
}""")

# the parked states
sub("crates/rdil-ui/src/input.rs", """/// A pushed event: a pointer's, or a key.""", """/// What a session keeps while another is the tree's (DIL's input::Session): parked here,
/// swapped in by [`Tree::use_session`].
#[derive(Debug, Default)]
pub(crate) struct Parked {
    queue: Vec<Queued>,
    hover_at: Vec2,
    hover_in: bool,
    hover_root: Option<ItemId>,
    cursor: i32,
    modifiers: i32,
    key_serial: u32,
    key_results: Vec<crate::focus::KeyResult>,
    key_focus: bool,
}

/// A pushed event: a pointer's, or a key.""")

sub("crates/rdil-ui/src/input.rs", """impl Tree {
    /// A number for a component: what its handlers' [`Fire`]s carry, so routing's""", """impl Tree {
    /// Makes `s` the tree's input session: what the push side fills and what is asked of
    /// the modifiers, the cursor and the key results is that session's from now on. A
    /// host enters a window's session before it pushes that window's input or reads its
    /// cursor; routing enters the session of the frame it routes (`Ctx::session`).
    pub fn use_session(&mut self, s: crate::values::SessionId) {
        if s == self.session_active {
            return;
        }
        let mine = Parked {
            queue: std::mem::take(&mut self.input.queue),
            hover_at: self.input.hover_at,
            hover_in: self.input.hover_in,
            hover_root: self.input.hover_root,
            cursor: self.input.cursor,
            modifiers: self.input.modifiers,
            key_serial: self.focus.key_serial,
            key_results: std::mem::take(&mut self.focus.key_results),
            key_focus: self.focus.key_focus,
        };
        let old = self.session_active;
        self.sessions_parked.retain(|(id, _)| *id != old);
        self.sessions_parked.push((old, mine));
        let next = match self.sessions_parked.iter().position(|(id, _)| *id == s) {
            Some(i) => self.sessions_parked.swap_remove(i).1,
            None => Parked { hover_at: Vec2::new(-1.0e9, -1.0e9), ..Parked::default() },
        };
        self.input.queue = next.queue;
        self.input.hover_at = next.hover_at;
        self.input.hover_in = next.hover_in;
        self.input.hover_root = next.hover_root;
        self.input.cursor = next.cursor;
        self.input.modifiers = next.modifiers;
        self.focus.key_serial = next.key_serial;
        self.focus.key_results = next.key_results;
        self.focus.key_focus = next.key_focus;
        self.session_active = s;
    }

    /// The session the tree is in.
    pub fn session(&self) -> crate::values::SessionId {
        self.session_active
    }

    /// A new session's id (DIL's input::new_session).
    pub fn new_session(&mut self) -> crate::values::SessionId {
        self.sessions_made += 1;
        crate::values::SessionId(self.sessions_made)
    }

    /// A session going (its window closed): what it kept goes with it.
    pub fn delete_session(&mut self, s: crate::values::SessionId) {
        if s == crate::values::SessionId::MAIN {
            return;
        }
        if self.session_active == s {
            self.use_session(crate::values::SessionId::MAIN);
        }
        self.sessions_parked.retain(|(id, _)| *id != s);
    }

    /// A number for a component: what its handlers' [`Fire`]s carry, so routing's""")

sub("crates/rdil-ui/src/input.rs", """    cx.tree.drag_frame_start();
    cx.tree.timers.frame_time = c.time;""", """    cx.tree.use_session(c.session);
    cx.tree.drag_frame_start();
    cx.tree.timers.frame_time = c.time;""")

sub("crates/rdil-ui/src/item.rs", """    pub(crate) input: InputState,""", """    pub(crate) input: InputState,
    /// the input session the tree is in, and the others' states while they are not (D69)
    pub(crate) session_active: crate::values::SessionId,
    pub(crate) sessions_parked: Vec<(crate::values::SessionId, crate::input::Parked)>,
    pub(crate) sessions_made: u32,""")
sub("crates/rdil-ui/src/item.rs", """            input: InputState::default(),""", """            input: InputState::default(),
            session_active: crate::values::SessionId::MAIN,
            sessions_parked: Vec::new(),
            sessions_made: 0,""")

# every Ctx literal
lits = [
    "crates/rdil-host-windows/src/app.rs",
    "crates/rdil-test/src/case.rs",
    "crates/rdil-test/src/screen.rs",
    "crates/rdil-ui/src/timer.rs",
    "rdilc/src/emit/blocks_more.rs",
    "rdilc/src/emit/mod.rs",
]
pat = re.compile(r"(Ctx \{\{? ?scale:[^}]*?time: ?[^},]+?)( \}\}?)")
for f in lits:
    p = R / f
    s = p.read_text(encoding="utf-8")
    n = 0
    def rep(m):
        global n
        n += 1
        return m.group(1) + ", session: " + ("crate::values::SessionId::MAIN" if f.startswith("crates/rdil-ui") else "Default::default()") + m.group(2)
    s2 = pat.sub(rep, s)
    p.write_text(s2, encoding="utf-8")
    print(f, n)
