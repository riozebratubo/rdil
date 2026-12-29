//! What the display heard that the tree takes the same way wherever it is: drags from
//! other apps and the input method (DIL's dil_desktop_x11.cpp and dil_desktop_wayland.cpp
//! call the runtime for these themselves). The app's host and the preview's reload library
//! both go through here.

use crate::clipboard;
use crate::display::ImeContext;
use rdil_ui::item::Tree;
use rdil_ui::textinput::{EchoMode, ImeNotice};
use rdil_ui::{ItemId, Vec2};

/// The types a drag offers that a DropArea can take.
fn usable(mimes: &[String]) -> bool {
    mimes.iter().any(|m| m == "text/uri-list" || m.starts_with("text/plain") || m == "UTF8_STRING")
}

/// A drag over the window whose content root is `root` (None: the main one). Answers
/// whether it would be taken (the tree's `external_drag_action` says how). Our own drag is
/// taken whatever it carries.
pub fn drag_over(tree: &mut Tree, root: Option<ItemId>, x: f32, y: f32, mimes: &[String]) -> bool {
    if !tree.external_drag_active() && !usable(mimes) {
        return false;
    }
    tree.external_drag_in(root);
    let at = Vec2::new(x, y);
    if tree.external_drag_active() {
        tree.external_drag_move(at);
    } else {
        tree.external_drag_enter(at);
    }
    tree.external_drag_over(at)
}

/// ...and dropped there: files when it names any, else its text.
pub fn drop(tree: &mut Tree, root: Option<ItemId>, x: f32, y: f32, data: &[(String, Vec<u8>)]) {
    tree.external_drag_in(root);
    let of = |want: &dyn Fn(&str) -> bool| data.iter().find(|d| want(&d.0)).map(|d| String::from_utf8_lossy(&d.1).into_owned());
    let files = of(&|m| m == "text/uri-list").map_or_else(Vec::new, |l| clipboard::paths_of(&l));
    let text = if files.is_empty() { of(&|m| m.starts_with("text/plain") || m == "UTF8_STRING" || m == "text/uri-list").unwrap_or_default() } else { String::new() };
    tree.external_drag_drop(Vec2::new(x, y), &files, &text);
}

/// The input method deletes UTF-8 bytes round `target`'s cursor.
pub fn ime_delete(tree: &mut Tree, target: ItemId, before: usize, after: usize) {
    let Some(st) = tree.ime_state(target) else { return };
    let cursor = st.text.char_indices().nth(st.sel_end.max(0) as usize).map_or(st.text.len(), |(i, _)| i);
    let mut from = cursor.saturating_sub(before);
    while !st.text.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = (cursor + after).min(st.text.len());
    while !st.text.is_char_boundary(to) {
        to += 1;
    }
    let at = |b: usize| st.text[..b].chars().count() as i32;
    tree.edit(target).remove(at(from), at(to));
}

/// Follows which editor asked for the input method, in `target`, and answers what it is to
/// be told of it; None when none is focused.
pub fn ime_context(tree: &mut Tree, target: &mut Option<ItemId>) -> Option<ImeContext> {
    for (id, n) in tree.take_ime_notices() {
        match n {
            ImeNotice::Show => *target = Some(id),
            ImeNotice::Hide => {
                if *target == Some(id) {
                    *target = None;
                    // composition ends with the focus: what was composed is dropped
                    tree.ime(id, false, "");
                }
            }
            ImeNotice::Update { .. } => {}
        }
    }
    let id = (*target)?;
    let st = tree.ime_state(id)?;
    let byte = |cp: i32| st.text.char_indices().nth(cp.max(0) as usize).map_or(st.text.len(), |(i, _)| i);
    // the cursor is the selection's moving end
    let (cursor, anchor) = (byte(st.sel_end), byte(st.sel_start));
    let password = st.echo_mode != EchoMode::Normal;
    Some(ImeContext { caret: tree.ime_caret_rect(id), text: if password { String::new() } else { st.text.clone() }, cursor: if password { 0 } else { cursor }, anchor: if password { 0 } else { anchor }, hints: st.input_method_hints, password })
}
