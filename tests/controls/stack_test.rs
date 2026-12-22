//! A header, a StackLayout of pages that takes what is left and a line under it; and a
//! StackView's page hooks that add and drop stacks mid-operation (DIL's
//! tests/controls-core/stack_dtest.cpp), against screens/stack-probe.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{rdil_test, rdil_test_main, verify, verify2};
use rdil_test_controls::style::stack_probe::StackProbe;
use rdil_ui::generated::Kind;
use rdil_ui::input::{Args, Fire};
use rdil_ui::nav;
use rdil_ui::{Cx, ItemId};

rdil_test!(Stack, everything_stays_on_screen, {
    rdil_test_controls::install_font();
    // dp: the original's 1080x2170 px region at its 2.75 scale
    let mut s: Screen<StackProbe> = Screen::with(ScreenOptions { width: 1080.0 / 2.75, height: 2170.0 / 2.75, scale: 2.75, dt: 0.016, start: 0.0 });
    s.frames(5); // the constructor's own frame is the first of the original's six
    let bottom = 2170.0;
    let (pages, view, root) = (s.pages(), s.view(), s.root());
    let t = &s.cx().tree;
    let n = (0..).take_while(|&i| t.child_at(root, i).is_some()).count();
    let tail = if n >= 3 { t.child_at(root, n - 1).map(|k| t.frame(k)).unwrap_or_default() } else { Default::default() };
    let (pages, view) = (t.frame(pages), t.frame(view));
    verify2!(pages.y + pages.h <= bottom + 0.5, "the pages stack stays within the region");
    verify2!(view.y + view.h <= bottom + 0.5, "the gallery-shaped ScrollView page stays within the region");
    verify2!(tail.y + tail.h <= bottom + 0.5, "the line under the pages stays within the region");
});

// Review 2026-11-05c: a StackView's page hooks run the app's handlers in the middle of a
// stack operation. A handler that touched StackViews with no entry yet grew the registry,
// and one that destroyed the view left the operation reading a destroyed entry. In rdil
// the hooks are Fires delivered through the dispatcher (D59): the registry is indexed,
// and an index kept across a hook is as stale as DIL's reference was.
fn rect(cx: &mut Cx) -> ItemId {
    cx.tree.create(Kind::Rectangle(Default::default()))
}

fn container(cx: &mut Cx) -> ItemId {
    cx.tree.create(Kind::Item(Default::default()))
}

const GROW: Fire = Fire { owner: 9001, index: 0 };
const UP: Fire = Fire { owner: 9001, index: 1 };
const GONE: Fire = Fire { owner: 9001, index: 2 };

rdil_test!(Stack, page_hooks_may_add_and_drop_stacks, {
    let mut cx = Cx::manual();
    let cx = &mut cx;
    let (owner_a, owner_b) = (container(cx), container(cx));
    let others: Vec<(ItemId, ItemId)> = (0..64).map(|_| (container(cx), container(cx))).collect();
    let bx = container(cx);
    let p: Vec<ItemId> = (0..4).map(|_| rect(cx)).collect();
    for &k in &p {
        cx.tree.add(bx, k);
    }
    let mut activated = 0;
    {
        // the hooks: grow the registry by 64 stacks, count an activation, drop owner_b
        let mut d = |cx: &mut Cx, f: Fire, _: &mut Args| {
            if f == GROW {
                for &(o, pane) in &others {
                    nav::stack_init(cx, &mut |_, _, _| {}, o, pane, None);
                }
            } else if f == UP {
                activated += 1;
            } else if f == GONE {
                nav::stack_drop(cx, &mut |_, _, _| {}, owner_b);
            }
        };
        nav::stack_init(cx, &mut d, owner_a, bx, Some(p[0]));
        nav::stack_push(cx, &mut d, owner_a, Some(p[1]));
        nav::stack_push(cx, &mut d, owner_a, Some(p[2]));
        nav::stack_push(cx, &mut d, owner_a, Some(p[3]));
    }
    verify!(nav::stack_depth(cx, owner_a) == 4);
    // Removing p3 makes 64 new stacks: the registry grows several times over.
    nav::stack_page_hook(cx, p[3], nav::STACK_REMOVED, GROW);
    nav::stack_page_hook(cx, p[0], nav::STACK_ACTIVATED, UP);
    let popped = {
        let mut d = |cx: &mut Cx, f: Fire, _: &mut Args| {
            if f == GROW {
                for &(o, pane) in &others {
                    nav::stack_init(cx, &mut |_, _, _| {}, o, pane, None);
                }
            } else if f == UP {
                activated += 1;
            }
        };
        nav::stack_pop_to(cx, &mut d, owner_a, 0)
    };
    verify!(popped);
    verify!(nav::stack_depth(cx, owner_a) == 1);
    verify!(nav::stack_top(cx, owner_a) == Some(p[0]));
    verify2!(activated == 1, format!("the page uncovered hears it once (heard {activated})"));

    // A view that goes away from its own page's hook mid-pop.
    let box2 = container(cx);
    let (q0, q1) = (rect(cx), rect(cx));
    cx.tree.add(box2, q0);
    cx.tree.add(box2, q1);
    let mut d = |cx: &mut Cx, f: Fire, _: &mut Args| {
        if f == GONE {
            nav::stack_drop(cx, &mut |_, _, _| {}, owner_b);
        }
    };
    nav::stack_init(cx, &mut d, owner_b, box2, Some(q0));
    nav::stack_push(cx, &mut d, owner_b, Some(q1));
    nav::stack_page_hook(cx, q1, nav::STACK_REMOVED, GONE);
    verify!(nav::stack_pop_to(cx, &mut d, owner_b, 0));
    verify2!(nav::stack_depth(cx, owner_b) == 0, "a view dropped mid-pop starts again empty");
    let mut none = |_: &mut Cx, _: Fire, _: &mut Args| {};
    nav::stack_drop(cx, &mut none, owner_a);
    nav::stack_drop(cx, &mut none, owner_b);
    for &(o, _) in &others {
        nav::stack_drop(cx, &mut none, o);
    }
});

rdil_test_main!();
