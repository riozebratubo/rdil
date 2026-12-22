//! The input method (text-input-v3). An editor with active focus
//! takes composition: the preedit is shown inline, the committed text typed into it, and
//! the compositor puts the candidate window at the caret. With none focused the text input
//! is disabled. State is double buffered on both sides: the compositor's events pile up
//! until `done`; ours go out at commit.

use super::Wayland;
use crate::display::{Event, ImeContext, WinId};
use rdil_sys::linux::wayland::*;

#[derive(Default)]
pub(super) struct Ime {
    input: Id,
    /// the compositor's text input entered one of our surfaces
    focused: bool,
    enabled: bool,
    context: Option<ImeContext>,
    preedit: Option<String>,
    commit: Option<String>,
    delete: (u32, u32),
}

/// Input-method hints to a content purpose.
fn purpose(c: &ImeContext) -> u32 {
    use zwp_text_input_v3::content_purpose as p;
    if c.password {
        p::PASSWORD
    } else if c.hints & 0x10000 != 0 {
        p::DIGITS
    } else if c.hints & 0x20000 != 0 {
        p::NUMBER
    } else if c.hints & 0x200000 != 0 {
        p::EMAIL
    } else if c.hints & 0x400000 != 0 {
        p::URL
    } else {
        p::NORMAL
    }
}

/// The text round the cursor that the protocol's cap lets through, with the cursor and
/// anchor in it.
fn around(text: &str, cursor: usize, anchor: usize) -> (&str, i32, i32) {
    const MAX: usize = 3500;
    if text.len() <= MAX {
        return (text, cursor.min(text.len()) as i32, anchor.min(text.len()) as i32);
    }
    let mut from = cursor.saturating_sub(MAX / 2).min(text.len());
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let mut to = (from + MAX).min(text.len());
    while !text.is_char_boundary(to) {
        to -= 1;
    }
    let part = &text[from..to];
    // a selection reaching past the window keeps its end at the window's edge
    let clamp = |v: usize| v.saturating_sub(from).min(part.len()) as i32;
    (part, clamp(cursor), clamp(anchor))
}

impl Wayland {
    pub(super) fn bind_text_input(&mut self) {
        if self.g.text_input.is_some() && self.g.seat.is_some() {
            self.ime.input = self.conn.create(self.g.text_input, zwp_text_input_manager_v3::req::GET_TEXT_INPUT, &[Arg::NewId, Arg::Object(self.g.seat)], &ZWP_TEXT_INPUT_V3, 1);
        }
    }

    pub(super) fn ime_set(&mut self, context: Option<&ImeContext>) {
        let changed = self.ime.context.as_ref() != context;
        self.ime.context = context.cloned();
        let ti = self.ime.input;
        if ti.is_none() || !self.ime.focused {
            return;
        }
        match context {
            None => {
                if std::mem::take(&mut self.ime.enabled) {
                    self.conn.request(ti, zwp_text_input_v3::req::DISABLE, &[]);
                    self.conn.request(ti, zwp_text_input_v3::req::COMMIT, &[]);
                    self.conn.flush();
                }
            }
            Some(_) if changed || !self.ime.enabled => self.ime_send(),
            Some(_) => {}
        }
    }

    fn ime_send(&mut self) {
        let ti = self.ime.input;
        let Some(c) = &self.ime.context else { return };
        let k = self.surf_ref(WinId::MAIN).map_or(1.0, |s| s.win.scale).max(0.1);
        if !self.ime.enabled {
            self.conn.request(ti, zwp_text_input_v3::req::ENABLE, &[]);
            self.conn.request(ti, zwp_text_input_v3::req::SET_CONTENT_TYPE, &[Arg::Uint(zwp_text_input_v3::content_hint::NONE), Arg::Uint(purpose(c))]);
            self.ime.enabled = true;
        }
        let (text, cursor, anchor) = around(&c.text, c.cursor, c.anchor);
        self.conn.request(ti, zwp_text_input_v3::req::SET_SURROUNDING_TEXT, &[Arg::Str(text), Arg::Int(cursor), Arg::Int(anchor)]);
        self.conn.request(ti, zwp_text_input_v3::req::SET_TEXT_CHANGE_CAUSE, &[Arg::Uint(zwp_text_input_v3::change_cause::OTHER)]);
        let r = c.caret;
        let h = ((r.h / k + 0.5) as i32).max(1);
        self.conn.request(ti, zwp_text_input_v3::req::SET_CURSOR_RECTANGLE, &[Arg::Int((r.x / k) as i32), Arg::Int((r.y / k) as i32), Arg::Int(1), Arg::Int(h)]);
        self.conn.request(ti, zwp_text_input_v3::req::COMMIT, &[]);
        self.conn.flush();
    }

    pub(super) fn ime_event(&mut self, e: &rdil_sys::linux::wayland::Event) {
        match e.opcode {
            zwp_text_input_v3::ev::ENTER => {
                self.ime.focused = true;
                self.ime.enabled = false;
                self.ime_send();
            }
            zwp_text_input_v3::ev::LEAVE => {
                self.ime.focused = false;
                self.ime.enabled = false;
                // composition ends with the focus: what was being composed is dropped
                self.events.push(Event::Ime { commit: false, text: String::new() });
            }
            zwp_text_input_v3::ev::PREEDIT_STRING => self.ime.preedit = Some(e.str(0).to_string()),
            zwp_text_input_v3::ev::COMMIT_STRING => self.ime.commit = Some(e.str(0).to_string()),
            zwp_text_input_v3::ev::DELETE_SURROUNDING_TEXT => self.ime.delete = (e.uint(0), e.uint(1)),
            zwp_text_input_v3::ev::DONE => {
                let (before, after) = std::mem::take(&mut self.ime.delete);
                if before != 0 || after != 0 {
                    self.events.push(Event::ImeDelete { before, after });
                }
                if let Some(c) = self.ime.commit.take()
                    && !c.is_empty()
                {
                    self.events.push(Event::Ime { commit: true, text: c });
                }
                self.events.push(Event::Ime { commit: false, text: self.ime.preedit.take().unwrap_or_default() });
                if let Some(s) = self.surf(WinId::MAIN) {
                    s.win.wants_frame = true;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn surrounding_window() {
        let text = "é".repeat(4000);
        let (part, cursor, anchor) = super::around(&text, 6000, 0);
        assert!(part.len() <= 3500);
        assert!(part.is_char_boundary(cursor as usize));
        assert_eq!(anchor, 0);
    }
}
