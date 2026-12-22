//! dilc's `struct Env` (dil_sema.cpp 4964): where an expression or a statement is being
//! checked, and where what it reads is recorded.
//!
//! dilc's Env holds pointers, and copies of an Env (`Env sub = env;`) share what they point
//! at. Here those pointers are ids into Sema's scratch arenas (`Scratch`), so an Env is a
//! plain Clone and the sharing stays (DECISIONS.md D14, 2026-12-06): `SlotAt::Info(i)` is a
//! slot of the Info being built (`Sema::current_info`), `SlotAt::Sink(i)` a scratch slot.
//! Whoever makes a scratch entry moves its result back where it belongs afterwards.

use super::info::Slot;
use crate::ast::*;
use std::rc::Rc;

/// Where an Env's reads are recorded (dilc's `Slot*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotAt {
    /// `&info.slots[i]`, of `Sema::current_info`
    Info(usize),
    /// a scratch slot (`Slot sink;` in dilc), `Scratch::sinks[i]`
    Sink(usize),
    /// `&fns_[i].reads`: what function i's own body reads
    Fn(usize),
}

#[derive(Clone, Debug)]
pub struct Env {
    pub comp: Option<CompId>,
    /// dilc's `Info* info`: always the component's own, `Sema::current_info`, when set
    pub info: bool,
    /// the element a binding or handler is on
    pub elem: Option<ElemId>,
    /// set while checking a function body (a copy: dilc reads them only)
    pub params: Option<Rc<Vec<Param>>>,
    /// the params are a Keys handler's (dilc asks `env.params == &keys_signal_decl()->params`)
    pub keys_params: bool,
    /// where reads are recorded; None in handlers
    pub slot: Option<SlotAt>,
    /// we are in a length context
    pub length: bool,
    /// an animation element's duration: 200ms, 0.2s
    pub duration: bool,
    /// The block property whose own init is being checked: its name does not shadow the
    /// repeat's context there, so `required property int index` is filled from the repeat,
    /// not from itself (dilc review pass 2, 2026-10-18).
    pub self_prop: Option<PropRef>,
    /// where ViewTransition.* may be read: set once it is, through every copy
    /// (`Scratch::flags`)
    pub view_read: Option<usize>,

    /// A global's own binding. Its sibling properties are in scope by their bare names,
    /// and every global property it reads is recorded here (`Scratch::global_reads`).
    pub global_self: Option<GlobalId>,
    pub global_reads: Option<usize>,
    /// ...and every platform fact it reads, Screen.fontScale for a `14sp`
    /// (`Scratch::int_lists`).
    pub platform_reads: Option<usize>,

    /// Statements, in a function or a handler. A binding has none of these, and is told
    /// apart from a function by fn < 0 with a slot to record into.
    pub func: Option<FuncRef>,
    /// its index in comp->funcs
    pub fn_: i32,
    /// where locals are declared (`Scratch::bodies`)
    pub body: Option<usize>,
    /// The one handler that returns a value -- onBackPressed, whose `true` means "I took
    /// the key, do not leave the app". Void everywhere else, which is what makes `return
    /// <value>` an error in an ordinary handler.
    pub handler_ret: Type,
    /// A function literal given to an instance's `property function` (S3-4, S3-9): the
    /// function it replaces, so `return` is worded by it and what the body writes is
    /// recorded here (`Scratch::strings`) -- a pure function's body may not.
    pub override_of: Option<FuncRef>,
    pub writes_out: Option<usize>,
    /// A binding written as a block (ExprKind::Stmts): what its `return` gives.
    pub block_ret: Option<Type>,
    /// Converting where a value is given (check_assign()); only the value's
    /// own top, never what is inside it.
    pub coerce: bool,
    /// visible locals, innermost last (`Scratch::scopes`)
    pub scope: Option<usize>,
    /// enclosing for/while loops
    pub loops: i32,
}

impl Default for Env {
    fn default() -> Self {
        Env {
            comp: None,
            info: false,
            elem: None,
            params: None,
            keys_params: false,
            slot: None,
            length: false,
            duration: false,
            self_prop: None,
            view_read: None,
            global_self: None,
            global_reads: None,
            platform_reads: None,
            func: None,
            fn_: -1,
            body: None,
            handler_ret: Type::of(TypeKind::Void),
            override_of: None,
            writes_out: None,
            block_ret: None,
            coerce: false,
            scope: None,
            loops: 0,
        }
    }
}

/// What dilc keeps on the stack or in the File and points an Env at. An entry is made by
/// whoever makes the Env, and taken out again by it when done.
#[derive(Default, Debug)]
pub struct Scratch {
    pub sinks: Vec<Slot>,
    pub global_reads: Vec<Vec<(GlobalId, i32)>>,
    pub int_lists: Vec<Vec<i32>>,
    pub flags: Vec<bool>,
    pub strings: Vec<String>,
    pub scopes: Vec<Vec<(String, i32)>>,
    pub bodies: Vec<Vec<Local>>,
}

impl Scratch {
    pub fn sink(&mut self) -> SlotAt {
        self.sinks.push(Slot::default());
        SlotAt::Sink(self.sinks.len() - 1)
    }
    pub fn take_sink(&mut self, at: SlotAt) -> Slot {
        match at {
            SlotAt::Sink(i) => std::mem::take(&mut self.sinks[i]),
            SlotAt::Info(_) | SlotAt::Fn(_) => Slot::default(),
        }
    }
    pub fn reads(&mut self, v: Vec<(GlobalId, i32)>) -> usize {
        self.global_reads.push(v);
        self.global_reads.len() - 1
    }
    pub fn ints(&mut self, v: Vec<i32>) -> usize {
        self.int_lists.push(v);
        self.int_lists.len() - 1
    }
    pub fn flag(&mut self, v: bool) -> usize {
        self.flags.push(v);
        self.flags.len() - 1
    }
    pub fn string(&mut self, v: String) -> usize {
        self.strings.push(v);
        self.strings.len() - 1
    }
    pub fn scope(&mut self, v: Vec<(String, i32)>) -> usize {
        self.scopes.push(v);
        self.scopes.len() - 1
    }
    pub fn body(&mut self, v: Vec<Local>) -> usize {
        self.bodies.push(v);
        self.bodies.len() - 1
    }
}
