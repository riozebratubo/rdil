//! What makes a Text's links tappable (dil.cpp's TextLinkTap): see
//! [`crate::Text::on_link_activated`], which carries the address ([`Args::Text`]).

use crate::Cx;
use crate::input::{Args, Dispatch, Handler, HandlerId, Hook, What, drag_threshold, fire, grab_exclusive};
use crate::item::{ItemId, Tree};
use crate::values::{Ctx, Vec2};

/// The press on a link that is being watched.
#[derive(Clone, Debug, Default)]
pub struct TextLinkTap {
    /// the point's id, while one is down on a link
    point: Option<i32>,
    link: String,
}

impl Tree {
    /// Tappable from the first frame it has something to say a tap to (Text::paint).
    pub(crate) fn text_link_ready(&mut self, id: ItemId) {
        if self.text(id).is_none_or(|t| t.on_link_activated.is_none()) {
            return;
        }
        let has = self.get(id).is_some_and(|n| n.handlers.iter().any(|&h| matches!(self.handler(h).map(|hd| &hd.what), Some(What::Link(_)))));
        if !has {
            self.attach_handler(id, Handler::link(TextLinkTap::default()));
        }
    }

    /// The link of the character under a point of the screen, in the text's own place.
    fn link_under(&self, id: ItemId, p: Vec2) -> Option<String> {
        let scale = self.text(id)?.paint_scale();
        if scale <= 0.0 {
            return None;
        }
        let local = self.to_local(id, p);
        let f = self.frame(id);
        self.text_link_at(id, (local.x - f.x) / scale, (local.y - f.y) / scale).map(str::to_string)
    }
}

/// The hand over a link that answers a click; nothing of its own anywhere else.
pub(crate) fn cursor_at(t: &Tree, h: &Handler, at: Vec2) -> i32 {
    let Some(id) = h.parent else { return -1 };
    if t.text(id).is_none_or(|x| x.on_link_activated.is_none()) || t.link_under(id, at).is_none() {
        return -1;
    }
    13 // Dil.PointingHandCursor
}

fn of(cx: &mut Cx, h: HandlerId) -> Option<(ItemId, &mut TextLinkTap)> {
    let hd = cx.tree.handler_mut(h)?;
    let parent = hd.parent?;
    match &mut hd.what {
        What::Link(l) => Some((parent, l)),
        _ => None,
    }
}

pub(crate) fn press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    let (point, pos) = (cx.tree.input.points[pi].id, cx.tree.input.points[pi].pos);
    let Some((id, l)) = of(cx, h) else { return };
    if l.point.is_some() || cx.tree.text(id).is_none_or(|t| t.on_link_activated.is_none()) {
        return;
    }
    // not on a link: the press is someone else's
    let Some(link) = cx.tree.link_under(id, pos) else { return };
    // On a link the press is the text's; a list under it can still take it back once it
    // becomes a drag.
    if !grab_exclusive(cx, d, h, c, pi) {
        return;
    }
    if let Some((_, l)) = of(cx, h) {
        l.point = Some(point);
        l.link = link;
    }
}

pub(crate) fn hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    if !matches!(hook, Hook::Release | Hook::Cancel) {
        return;
    }
    let p = cx.tree.input.points[pi];
    let Some((id, l)) = of(cx, h) else { return };
    if l.point != Some(p.id) {
        return;
    }
    l.point = None;
    let link = std::mem::take(&mut l.link);
    if hook != Hook::Release || p.exclusive != Some(h) || p.distance_from_press() > drag_threshold(c) {
        return;
    }
    if cx.tree.link_under(id, p.pos).as_deref() == Some(link.as_str()) {
        let f = cx.tree.text(id).and_then(|t| t.on_link_activated);
        fire(cx, d, f, Args::Text(link));
    }
}
