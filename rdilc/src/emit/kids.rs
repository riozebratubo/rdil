//! What a component asks of the components it holds, through one place (DIL's candidate 31,
//! table-driven child hooks; `SIZES.md`).
//!
//! A frame walks the components some ten times -- sync, flush, changes, polls, animations, a
//! fire, a signal -- and each walk asks every component held: leased, called with this one
//! as its holder, put back. Written out at each site that is a hundred bytes a child a walk.
//! So each component has `dil_hook`, which sends a [`Walk`] (rdil_ui::generated) to its own
//! method, and each holder has `dil_kid`, which hands a walk to the child of a number, and
//! `dil_made`, the same for what was created while running. The sites then name a number.
//!
//! Numbers: the components held outside any block come first, in the order they are
//! written, so a walk over all of them is a loop; those in copies of blocks follow, with
//! their places in `at`.

use super::Emitter;
use crate::ast::Element;
use std::fmt::Write as _;

/// One `dil_kid` knows: where its handle is, with `at[0]` and on for the rows, and its type.
#[derive(Clone, PartialEq)]
pub(super) struct Kid {
    path: String,
    ty: String,
}

/// `self.rep0[k0].rep1[k1].` as (`self.rep0[at[0]].rep1[at[1]].`, `k0, k1`).
fn rows_of(path: &str) -> (String, String) {
    let (mut out, mut at, mut rest) = (String::new(), Vec::new(), path);
    while let Some(i) = rest.find('[') {
        let Some(j) = rest[i..].find(']') else { break };
        let _ = write!(out, "{}[at[{}]]", &rest[..i], at.len());
        at.push(rest[i + 1..i + j].to_string());
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    (out, at.join(", "))
}

impl<'a> Emitter<'a> {
    /// At the start of a component: the ones held outside blocks get the first numbers.
    pub(super) fn kids_begin(&self, insts: &[&Element]) {
        *self.kids.borrow_mut() = insts.iter().map(|e| Kid { path: format!("self.{}", self.var(e)), ty: self.inst_type(e) }).collect();
        self.made.set(false);
    }

    /// A walk handed to the component `e` in the copy at `row` (`self.` outside blocks):
    /// an expression, true when it says so.
    pub(super) fn ask_kid(&self, e: &Element, row: &str, walk: &str, up: &str) -> String {
        let (path, at) = rows_of(&format!("{row}{}", self.var(e)));
        let kid = Kid { path, ty: self.inst_type(e) };
        let mut kids = self.kids.borrow_mut();
        let i = kids.iter().position(|k| *k == kid).unwrap_or_else(|| {
            kids.push(kid);
            kids.len() - 1
        });
        format!("self.dil_kid(cx, c, {i}, &[{at}], &mut Walk::{walk}, {up})")
    }

    /// ...to each of `these`, held outside blocks, in order; `then` runs when one says true.
    pub(super) fn ask_kids(&self, these: &[&Element], walk: &str, then: Option<&str>) -> String {
        let kids = self.kids.borrow();
        let ids: Vec<usize> = these.iter().filter_map(|e| kids.iter().position(|k| k.path == format!("self.{}", self.var(e)))).collect();
        let say = |i: &str| match then {
            Some(then) => format!("if self.dil_kid(cx, c, {i}, &[], &mut Walk::{walk}, up) {{\n            {then}\n        }}"),
            None => format!("self.dil_kid(cx, c, {i}, &[], &mut Walk::{walk}, up);"),
        };
        match ids[..] {
            [] => String::new(),
            [one] => format!("        {}\n", say(&one.to_string())),
            _ => {
                let over = if ids.iter().enumerate().all(|(n, i)| *i == ids[0] + n) { format!("{}..{}", ids[0], ids[0] + ids.len()) } else { format!("{ids:?}") };
                format!("        for dil_i in {over} {{\n        {}\n        }}\n", say("dil_i"))
            }
        }
    }

    /// ...to each component created while running.
    pub(super) fn ask_made(&self, walk: &str, then: Option<&str>) -> String {
        self.made.set(true);
        let ask = format!("self.dil_made(cx, c, dil_root, &mut Walk::{walk}, up)");
        let one = match then {
            Some(then) => format!("if {ask} {{\n                {then}\n            }}"),
            None => format!("{ask};"),
        };
        format!("        {{\n            let mut dil_i = 0;\n            while let Some(dil_e) = self.dil_created.at(&cx.tree, dil_i) {{\n            dil_i += 1;\n            let Some(dil_root) = dil_e else {{ continue }};\n            {one}\n            }}\n        }}\n")
    }

    /// The signal's walk: the component on the path is running and is walked where it is;
    /// the others by handle, with the one on the path lent to the store meanwhile (D66), so
    /// a walk started inside one of them reaches it.
    pub(super) fn walk_kids(&self, these: &[&Element]) -> String {
        if these.is_empty() {
            return String::new();
        }
        self.here.set(true);
        format!(
            "        for dil_i in 0..{} {{\n            if !self.dil_kid_here(cx, c, dil_i, &[], e, &mut *below, up) {{\n                rdil_ui::signals::lend_head(cx, &mut *below, &mut |cx| {{\n                    self.dil_kid(cx, c, dil_i, &[], &mut Walk::Heard(e), up);\n                }});\n            }}\n        }}\n",
            these.len()
        )
    }

    pub(super) fn walk_kid(&self, e: &Element, row: &str) -> String {
        self.here.set(true);
        let ask = self.ask_kid(e, row, "Heard(e)", "up");
        let here = ask.replace("self.dil_kid(", "self.dil_kid_here(").replace("&mut Walk::Heard(e), up)", "e, &mut *below, up)");
        format!("        if !{here} {{\n            rdil_ui::signals::lend_head(cx, &mut *below, &mut |cx| {{\n                {ask};\n            }});\n        }}\n")
    }

    /// The arms of a `match i`, one for each type: `body` says what to do with `dil_h`.
    fn kid_arms(&self, body: &dyn Fn(&str) -> String) -> String {
        let kids = self.kids.borrow();
        let mut types: Vec<&str> = Vec::new();
        for k in kids.iter() {
            if !types.contains(&k.ty.as_str()) {
                types.push(&k.ty);
            }
        }
        let mut out = String::new();
        for ty in types {
            let mine: Vec<(usize, &Kid)> = kids.iter().enumerate().filter(|(_, k)| k.ty == ty).collect();
            let ids = mine.iter().map(|(i, _)| i.to_string()).collect::<Vec<_>>().join(" | ");
            let which = match &mine[..] {
                [(_, one)] => format!("{{path}}{}{{end}}", one.path),
                many => {
                    let (last, first) = many.split_last().expect("at least two");
                    let arms: String = first.iter().map(|(i, k)| format!("{i} => {{path}}{}{{end}}, ", k.path)).collect();
                    format!("match i {{ {arms}_ => {{path}}{}{{end}} }}", last.1.path)
                }
            };
            let _ = writeln!(out, "            {ids} => {{\n{}            }}", body(&format!("{ty}\u{1}{which}")));
        }
        out
    }

    /// At the end of a component: what its walks were written against.
    pub(super) fn kids_end(&self, o: &mut String, name: &str) {
        let _ = writeln!(
            o,
            "\n#[allow(unused_variables, clippy::all)]\nimpl {name} {{\n    /// A walk, for this component: what holds it calls nothing else of it.\n    #[inline(never)]\n    pub fn dil_hook(&mut self, cx: &mut Cx, c: &Ctx, w: &mut Walk<'_>, up: &mut dyn {name}Up) -> bool {{\n        match w {{\n            Walk::Sync(hidden) => self.sync_if(cx, c, *hidden, up),\n            Walk::Flush(level) => return self.flush_if(cx, c, *level, up),\n            Walk::Changed => self.run_changed(cx, c, up),\n            Walk::Later => return self.run_later(cx, c, up),\n            Walk::Poll => return self.poll_scroll(cx, c, up),\n            Walk::Step => return self.step_anims(cx, c, up),\n            Walk::Fire(f, args) => return self.dispatch(cx, c, *f, args, up),\n            Walk::Heard(e) => self.dil_walk(cx, c, e, up, &mut rdil_ui::signals::Path::Top),\n            Walk::Gone => self.dil_gone(cx, c, up),\n        }}\n        false\n    }}"
        );
        if !self.kids.borrow().is_empty() {
            let arms = self.kid_arms(&|t| {
                let (_, which) = t.split_once('\u{1}').unwrap_or_default();
                format!("                let dil_h = {};\n                dil_h.try_update(cx, |k, cx| k.dil_hook(cx, c, w, &mut {name}With {{ this: self, up }}))\n", which.replace("{path}", "").replace("{end}", ""))
            });
            let _ = writeln!(o, "\n    /// A walk, for the component held at `i` (`at`: its places in the blocks).\n    #[inline(never)]\n    fn dil_kid(&mut self, cx: &mut Cx, c: &Ctx, i: u32, at: &[usize], w: &mut Walk<'_>, up: &mut dyn {name}Up) -> bool {{\n        match i {{\n{arms}            _ => None,\n        }}\n        .unwrap_or(false)\n    }}");
            if self.here.get() {
                let arms = self.kid_arms(&|t| {
                    let (ty, which) = t.split_once('\u{1}').unwrap_or_default();
                    format!("                let own = {};\n                if let Some(k) = k.downcast_mut::<{ty}>()\n                    && k.owner() == own\n                {{\n                    k.dil_walk(cx, c, e, &mut {name}With {{ this: self, up }}, &mut **rest);\n                    return true;\n                }}\n", which.replace("{path}", "").replace("{end}", "_owner"))
                });
                let _ = writeln!(o, "\n    /// The same for a signal, when that component is the one on the path: it is running,\n    /// and walked where it is.\n    #[inline(never)]\n    fn dil_kid_here(&mut self, cx: &mut Cx, c: &Ctx, i: u32, at: &[usize], e: &rdil_ui::signals::Signal, below: &mut rdil_ui::signals::Path<'_>, up: &mut dyn {name}Up) -> bool {{\n        let rdil_ui::signals::Path::At(k, _, rest) = below else {{ return false }};\n        match i {{\n{arms}            _ => {{}}\n        }}\n        false\n    }}");
            }
        }
        if self.made.get() {
            let arms: String = self.f.components.iter().map(|k| format!("        if let Some(dil_h) = cx.tree.instance::<{}>(Some(root)) {{\n            return dil_h.try_update(cx, |k, cx| k.dil_hook(cx, c, w, &mut {name}With {{ this: self, up }})).unwrap_or(false);\n        }}\n", k.name)).collect();
            // what no type here names -- a component a Host's document made (DYNAMIC) -- is
            // driven through the list, through its own Instance
            let rest = if self.opt.dyn_components.is_empty() { "false" } else { "self.dil_created.drive_root(cx, c, root, w)" };
            let _ = writeln!(o, "\n    /// A walk, for a component created while running, by its type.\n    #[inline(never)]\n    fn dil_made(&mut self, cx: &mut Cx, c: &Ctx, root: ItemId, w: &mut Walk<'_>, up: &mut dyn {name}Up) -> bool {{\n{arms}        {rest}\n    }}");
        }
        let _ = writeln!(o, "}}");
        self.here.set(false);
    }
}
