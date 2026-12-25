//! Which row is swiped open (dil_swipe.h / .cpp).
//!
//! One keeps SwipeDelegate open at a time, and two rows are two instances with no way
//! to reach each other from DIL. So a row that opens says so here, and whichever was open
//! before is told to close.
//!
//! A row is its instance's root item, and what closes it is a [`Fire`] for its own
//! `swipeClose()` (D59); the state is the context's (D31). Back and Escape close a row
//! that is open, after any popup above it ([`take_back_key`]: DIL's back-key ranks).

use crate::call::{Call, call};
use crate::cx::Cx;
use crate::input::{Dispatch, Fire};
use crate::item::ItemId;

/// The row that is open, and how it is closed.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Swipes {
    open: Option<(ItemId, Fire)>,
}

/// Said when a row has opened: `close` is how whichever row was open before is closed
/// again (it runs that row's settling animation).
pub fn swipe_opened(cx: &mut Cx, d: Dispatch<'_>, row: ItemId, close: Fire) {
    if let Some((was, shut)) = cx.swipes.open
        && was != row
    {
        cx.swipes.open = None; // before the call: closing says nothing back here
        call(cx, d, Some(shut), Call::new());
    }
    cx.swipes.open = Some((row, close));
}

/// Said when a row goes away.
pub fn swipe_left(cx: &mut Cx, row: ItemId) {
    if cx.swipes.open.is_some_and(|o| o.0 == row) {
        cx.swipes.open = None;
    }
}

/// Whether any row is open at all: what the back key asks before it takes the press, since
/// it has to decide on the way down.
pub fn swipe_any_open(cx: &Cx) -> bool {
    cx.swipes.open.is_some()
}

/// Closes whichever row is open, if any, and says whether there was one.
pub fn swipe_close_open(cx: &mut Cx, d: Dispatch<'_>) -> bool {
    let Some((_, shut)) = cx.swipes.open.take() else { return false };
    call(cx, d, Some(shut), Call::new());
    true
}

/// Back and Escape, a press: what is open above the screen closes before anything in the
/// tree hears the key, highest rank first (DIL's overlay::take_back_key and its
/// kBackRank*): a popup, menu, drawer or combo box's list (30), then a row swiped open
/// (20). Says whether anything took it.
pub fn take_back_key(cx: &mut Cx, d: Dispatch<'_>) -> bool {
    crate::popup::close_top(cx, &mut *d) || swipe_close_open(cx, d)
}

/// ...and the page stacks, asked once the tree and the Shortcuts have left the key alone
/// (DIL's take_back_key_late): a Navigator's newest routed page (15: navigator.rs), then
/// a StackView's pushed page (10: nav.rs). So Escape on a pushed page is first the
/// focused control's -- a table's cell editor, a calendar's page of years, a Shortcut
/// that discards an edit -- and pops the page only when none wants it.
pub fn take_back_key_late(cx: &mut Cx, d: Dispatch<'_>) -> bool {
    crate::navigator::back_key(cx, &mut *d) || crate::nav::stack_pop_topmost(cx, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::CALL_BASE;

    #[test]
    fn one_row_open_at_a_time() {
        let mut cx = Cx::manual();
        let a = cx.tree.create(crate::item::Kind::Item(Default::default()));
        let b = cx.tree.create(crate::item::Kind::Item(Default::default()));
        let (fa, fb) = (Fire { owner: 1, index: CALL_BASE }, Fire { owner: 2, index: CALL_BASE });
        let mut closed: Vec<u32> = Vec::new();
        let mut d = |_cx: &mut Cx, f: Fire, _a: &mut crate::input::Args| closed.push(f.owner);
        swipe_opened(&mut cx, &mut d, a, fa);
        swipe_opened(&mut cx, &mut d, a, fa); // the same row again: nobody is closed
        assert!(swipe_any_open(&cx));
        swipe_opened(&mut cx, &mut d, b, fb); // b opens: a is told to close
        // a row that went away is not closed
        swipe_left(&mut cx, a);
        assert!(swipe_any_open(&cx));
        // Back closes the open one, once
        assert!(take_back_key(&mut cx, &mut d));
        assert!(!take_back_key(&mut cx, &mut d));
        swipe_left(&mut cx, b);
        assert_eq!(closed, [1, 2]);
    }
}
