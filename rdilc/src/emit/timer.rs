//! The Timer element (dil_emit.cpp's part of it), against rdil-ui's timer.rs. Its
//! properties are plain fields; what is its own is the methods and onTriggered.

use super::Emitter;
use crate::ast::{Element, Expr, HandlerKind};

impl<'a> Emitter<'a> {
    /// start(), stop(), restart(). `triggeredOnStart` runs onTriggered from inside the
    /// call, as DIL's does: the component writing the call holds the handler.
    pub(super) fn timer_call(&self, call: &Expr, e: &Element) -> String {
        let it = self.item(e);
        if call.text == "stop" {
            return format!("cx.tree.timer_stop({it})");
        }
        let on = e.handlers.iter().find(|h| h.kind == HandlerKind::Triggered);
        let Some(h) = on else {
            return format!("{{ cx.tree.timer_{}({it}); }}", call.text);
        };
        if !self.cur_up.get() {
            return self.todo("a Timer started where its onTriggered cannot run");
        }
        // a copy's: the call is written in its block, where the copy's places are in scope
        let places = e.owning_repeat.map(|b| self.el(b)).map_or(String::new(), |b| format!("{}, k{}", self.outer_args(b), b.repeat_index));
        format!("{{ if cx.tree.timer_{}({it}) {{ self.h{}(cx, c, up{places}); cx.tree.timer_started({it}); }} }}", call.text, h.index)
    }
}
