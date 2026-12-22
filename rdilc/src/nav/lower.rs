//! `Navigator { routes: Nav ... }`, lowered before sema (dilc's
//! dil_nav_lower.cpp).
//!
//! The element a component writes stays, as the generic Navigator control
//! (controls/nav/navigator.dil: it hears the stacks and keeps the back stack true). What
//! is particular to the app is generated beside it, as .dil text parsed by the ordinary
//! parser and spliced into the component:
//!
//!   * a Connections on the table's global, one handler per route signal;
//!   * per route, a function: write the arguments into the page, push the held page (or pop
//!     back to it), or create one into the stack's box;
//!   * placeOf's answer turned into a stack number, the stack moves by number, the setup
//!     (stacks, persist, how `current` reaches the global) and the replay of what was
//!     persisted.
//!
//! Where DIL generates each route's dispatch as one native C++ function, rdil writes the
//! moves as .dil statements (`bookPage.bookId = a0`, `stack.push(page)`) and keeps native
//! Rust for what only the runtime can do: the Navigator's bookkeeping
//! (`rdil_ui::navigator`), the stacks' quiet pops, and making a page or a popup. Every
//! native takes the elements it needs as arguments, so none needs an accessor.
//!
//! Everything checkable about a route against the app's components is checked here, where
//! the pages and the stacks are in sight; the messages are dilc's.

use super::{NavCatalog, NavFile, nav_dil_type, rs_str};
use crate::ast::{Block, Component, ElemId, ExprKind, File, FuncDecl, PropDecl, StmtKind, TypeKind};
use crate::diag::Diags;
use crate::emit::snake;

#[derive(Clone, Copy, Default)]
struct Held {
    page: Option<ElemId>,
    /// the managed stack it is written in
    k: i32,
}

fn walk(f: &File, e: ElemId, out: &mut Vec<ElemId>) {
    out.push(e);
    for &c in &f.elem(e).children {
        walk(f, c, out);
    }
}

fn all_in(f: &File, root: ElemId) -> Vec<ElemId> {
    let mut v = Vec::new();
    walk(f, root, &mut v);
    v
}

fn find_id(f: &File, root: ElemId, id: &str) -> Option<ElemId> {
    all_in(f, root).into_iter().find(|&e| f.elem(e).has_id(id))
}

/// The element `e` sits in, searched from `root`.
fn parent_of(f: &File, root: ElemId, e: ElemId) -> Option<ElemId> {
    all_in(f, root).into_iter().find(|&p| f.elem(p).children.contains(&e))
}

fn find_component<'a>(f: &'a File, name: &str) -> Option<&'a Component> {
    f.components.iter().find(|c| c.name == name)
}

/// Whether component `kind` is built on `base`, at any distance.
fn derives(f: &File, kind: &str, base: &str) -> bool {
    find_component(f, kind).is_some_and(|c| c.base == base || c.ancestors.iter().any(|a| a == base))
}

fn find_func<'a>(c: &'a Component, name: &str) -> Option<&'a FuncDecl> {
    c.funcs.iter().find(|f| f.name == name)
}

fn find_prop<'a>(c: &'a Component, name: &str) -> Option<&'a PropDecl> {
    c.props.iter().find(|p| p.name == name && !p.hidden)
}

/// The ids every `return x` in placeOf names, in order; Err(loc) when one returns
/// something else.
fn returned_ids(b: &Block, out: &mut Vec<String>) -> Result<(), crate::diag::Loc> {
    for s in b {
        if s.kind == StmtKind::Return {
            let Some(v) = s.value.as_deref().filter(|v| v.kind == ExprKind::Ident) else { return Err(s.loc) };
            if !out.contains(&v.text) {
                out.push(v.text.clone());
            }
        }
        returned_ids(&s.body, out)?;
        returned_ids(&s.else_body, out)?;
    }
    Ok(())
}

/// RDILC_NAV_DUMP=1 prints the generated text, for whoever is changing it.
fn nav_dump() -> bool {
    std::env::var("RDILC_NAV_DUMP").is_ok_and(|v| !v.is_empty() && v != "0")
}

struct Lowering<'a> {
    cat: &'a NavCatalog,
    notes: &'a mut Vec<String>,
}

impl Lowering<'_> {
    fn one(&mut self, file: &mut File, ci: usize, nav: ElemId, d: &mut Diags) -> bool {
        let comp_name = file.components[ci].name.clone();
        let Some(comp_root) = file.components[ci].root else { return false };
        // routes: Nav -- the table, read here and taken out: the control has no such property
        let mut table: Option<&NavFile> = None;
        let props = file.elem(nav).props.clone();
        for (i, a) in props.iter().enumerate() {
            if a.name != "routes" {
                continue;
            }
            let Some(v) = a.value.as_deref().filter(|v| v.kind == ExprKind::Ident) else {
                d.error(a.loc, "a Navigator's `routes:` names the table a .nav declares, as in `routes: Nav`");
                return false;
            };
            table = self.cat.find(&v.text);
            if table.is_none() {
                let known = self.cat.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", ");
                d.error(a.loc, format!("no .nav declares `routes {}`{}", v.text, if known.is_empty() { "; the app lists none (`routes` in build.rs, DIL's ROUTES)".to_string() } else { format!("; the app's tables are {known}") }));
                return false;
            }
            file.elem_mut(nav).props.remove(i);
            break;
        }
        let Some(table) = table else {
            d.error(file.elem(nav).loc, "a Navigator says which routes it serves: `routes: Nav`, the name a .nav's `routes` line gives");
            return false;
        };

        // stack:, persist: and reload:
        let (mut stack_id, mut persist, mut reload) = (String::new(), false, false);
        for a in &file.elem(nav).props {
            match a.name.as_str() {
                "stack" => {
                    let Some(v) = a.value.as_deref().filter(|v| v.kind == ExprKind::Ident) else {
                        d.error(a.loc, "a Navigator's `stack:` is a StackView's id");
                        return false;
                    };
                    stack_id = v.text.clone();
                }
                "persist" => {
                    let Some(v) = a.value.as_deref().filter(|v| v.kind == ExprKind::BoolLit) else {
                        d.error(a.loc, "a Navigator's `persist:` is true or false as written: whether the back stack is kept is decided when the app is built");
                        return false;
                    };
                    persist = v.bval;
                }
                "reload" => {
                    let Some(v) = a.value.as_deref().filter(|v| v.kind == ExprKind::BoolLit) else {
                        d.error(a.loc, "a Navigator's `reload:` is true or false as written: what reopening a page does is decided when the app is built");
                        return false;
                    };
                    reload = v.bval;
                }
                _ => {}
            }
        }
        let nav_loc = file.elem(nav).loc;
        if stack_id.is_empty() {
            d.error(nav_loc, "a Navigator names the stack its routes go on: `stack: <StackView id>`");
            return false;
        }

        // the managed stacks: `stack:` first, then each placeOf returns
        let mut stacks = vec![stack_id];
        let place = file.elem(nav).local_func_decls.iter().find(|f| f.name == "placeOf").cloned();
        if let Some(place) = &place {
            if place.params.len() != 1 {
                d.error(place.loc, format!("placeOf takes the route: `function placeOf(route: {}.Route) -> element`", table.name));
                return false;
            }
            if let Err(bad) = returned_ids(&place.body.stmts, &mut stacks) {
                d.error(bad, "placeOf returns one of the stacks by its id, as in `return landscapeStack`: those are the stacks the Navigator manages");
                return false;
            }
        }
        let mut stack_elems = Vec::new();
        for s in &stacks {
            let Some(e) = find_id(file, comp_root, s) else {
                d.error(nav_loc, format!("the Navigator's stack '{s}' is no element of {comp_name}"));
                return false;
            };
            if file.elem(e).kind != "StackView" {
                d.error(file.elem(e).loc, format!("'{s}' is a {}; a Navigator's routes go on a StackView", file.elem(e).kind));
                return false;
            }
            stack_elems.push(e);
        }
        if file.elem(nav).id.is_empty() {
            let n = file.elem_mut(nav);
            n.id = "dilnavNavigator".into();
            n.made_id = true;
        }

        // each route: held (written inside a managed stack) or created
        let mut held = vec![Held { page: None, k: -1 }; table.routes.len()];
        let mut creatable = vec![true; table.routes.len()];
        let mut routed = vec![false; table.routes.len()];
        let mut ok = true;
        for (ri, r) in table.routes.iter().enumerate() {
            let Some(t) = find_component(file, &r.target) else {
                d.error(nav_loc, format!("{}:{}: route '{}' shows {}, which is not a component {comp_name} can see; import the file that declares it", table.source, r.target_loc.line, r.name, r.target));
                ok = false;
                continue;
            };
            for (k, &se) in stack_elems.iter().enumerate() {
                for &ch in &file.elem(se).children {
                    if file.elem(ch).kind != r.target {
                        continue;
                    }
                    if held[ri].page.is_some_and(|p| p != ch) {
                        d.error(file.elem(ch).loc, format!("two {} pages are written in the Navigator's stacks; route '{}' would not know which one it opens", r.target, r.name));
                        ok = false;
                    }
                    held[ri] = Held { page: Some(ch), k: k as i32 };
                }
            }
            // none of exactly that kind: a page DERIVED from the target holds the route --
            // unless another route shows that kind exactly and holds it itself
            if held[ri].page.is_none() {
                for (k, &se) in stack_elems.iter().enumerate() {
                    for &ch in &file.elem(se).children {
                        let kind = &file.elem(ch).kind;
                        if *kind == r.target || !derives(file, kind, &r.target) {
                            continue;
                        }
                        if table.routes.iter().any(|o| !o.popup && o.target == *kind) {
                            continue;
                        }
                        if let Some(p) = held[ri].page.filter(|&p| p != ch) {
                            d.error(file.elem(ch).loc, format!("two pages derived from {} are written in the Navigator's stacks ({} and {kind}); route '{}' would not know which one it opens", r.target, file.elem(p).kind, r.name));
                            ok = false;
                        }
                        held[ri] = Held { page: Some(ch), k: k as i32 };
                    }
                }
            }
            // `-> X popup`: a Popup, Dialog, Drawer or Menu, made over whatever page is up
            if r.popup {
                let popupish = ["Popup", "Dialog", "Drawer", "Menu"].iter().any(|k| t.base == *k || t.ancestors.iter().any(|a| a == k));
                if !popupish {
                    d.error(nav_loc, format!("{}:{}: route '{}' opens {} as a popup, and it is a {}; a popup route shows a Popup, a Dialog, a Drawer or a Menu", table.source, r.target_loc.line, r.name, r.target, t.base));
                    ok = false;
                }
                if let Some(p) = held[ri].page {
                    d.error(file.elem(p).loc, format!("route '{}' is a popup, made when it is opened; its {} is not written in a stack", r.name, r.target));
                    ok = false;
                }
            }
            // `function routed()`: called each time the route is served
            if let Some(fd) = find_func(t, "routed") {
                if !fd.params.is_empty() {
                    d.error(fd.loc, format!("{}'s routed() is called by the Navigator with nothing; the route's arguments are its properties by then", r.target));
                    ok = false;
                }
                routed[ri] = true;
            }
            for p in &r.params {
                let where_ = format!("{}:{}: ", table.source, p.loc.line);
                let Some(pd) = find_prop(t, &p.name) else {
                    d.error(nav_loc, format!("{where_}route '{}' passes '{}', but {} has no property of that name; a route's parameters are written into the page's properties", r.name, p.name, r.target));
                    ok = false;
                    continue;
                };
                let named = p.ty.kind == TypeKind::Named || pd.ty.kind == TypeKind::Named;
                if if named { pd.ty.name != p.ty.name } else { pd.ty != p.ty } {
                    d.error(nav_loc, format!("{where_}route '{}' passes '{}' as {}, but {}.{} is {}", r.name, p.name, nav_dil_type(&p.ty), r.target, p.name, crate::parser::type_name(&pd.ty)));
                    ok = false;
                }
                if pd.readonly {
                    d.error(nav_loc, format!("{where_}{}.{} is readonly; a route writes its parameters into the page", r.target, p.name));
                    ok = false;
                }
            }
            for pd in t.props.iter().filter(|pd| pd.required) {
                if r.params.iter().any(|p| p.name == pd.name) {
                    continue;
                }
                creatable[ri] = false;
                if held[ri].page.is_none() {
                    d.error(nav_loc, format!("{}:{}: route '{}' creates its {}, whose required property '{}' no parameter of the route gives", table.source, r.loc.line, r.name, r.target, pd.name));
                    ok = false;
                }
            }
            if let Some(p) = held[ri].page
                && file.elem(p).id.is_empty()
            {
                let e = file.elem_mut(p);
                e.id = format!("dilnavPage_{}", r.name);
                e.made_id = true;
            }
        }
        if !ok {
            return false;
        }

        for (ri, r) in table.routes.iter().enumerate() {
            if r.popup {
                self.notes.push(format!("route {} -> {}: a popup over the top page{}", r.name, r.target, if r.over.is_empty() { String::new() } else { format!(", opened over {} by a link", r.over) }));
            } else if let Some(p) = held[ri].page {
                // a held page that is its stack's first never leaves it, so `reload` has
                // nothing to do there
                let first = file.elem(stack_elems[held[ri].k as usize]).children.first() == Some(&p);
                let reloads = r.reload > 0 || (r.reload < 0 && reload);
                let pe = file.elem(p);
                self.notes.push(format!(
                    "route {} -> {}: held by {}{}{}{}{}",
                    r.name,
                    r.target,
                    pe.id,
                    if pe.made_id { " (unnamed)" } else { "" },
                    if pe.kind != r.target { format!(" (a {})", pe.kind) } else { String::new() },
                    if reloads {
                        if first { ", the first page of its stack, so never reloaded (it never leaves)" } else { ", reloaded when up" }
                    } else {
                        ""
                    },
                    if creatable[ri] { String::new() } else { format!("; {}.{}.push() opens it too, since a new one would lack a required property", table.name, r.name) }
                ));
            } else {
                self.notes.push(format!(
                    "route {} -> {}: created on demand{}",
                    r.name,
                    r.target,
                    if r.reload >= 0 { format!(", so its `{}` does nothing: no page is held to reload or keep", if r.reload > 0 { "reload" } else { "keep" }) } else { String::new() }
                ));
            }
        }

        // a page the Navigator makes is listed with the component's own creations, made
        // into a stack's box: the stacks are what it creates into (sema's create_target)
        if table.routes.iter().enumerate().any(|(ri, r)| r.popup || creatable[ri]) {
            for &se in &stack_elems {
                file.elem_mut(se).create_target = true;
            }
        }
        let held_ids: Vec<Option<String>> = held.iter().map(|h| h.page.map(|p| file.elem(p).id.clone())).collect();
        let text = splice_text(file, table, &file.elem(nav).id.clone(), &stacks, &held_ids, &creatable, &routed, persist, reload, place.is_some());
        splice(file, ci, nav, table, &text, d)
    }
}

/// The generated component, as .dil text.
#[allow(clippy::too_many_arguments)]
fn splice_text(file: &File, t: &NavFile, n: &str, stacks: &[String], held: &[Option<String>], creatable: &[bool], routed: &[bool], persist: bool, reload: bool, place: bool) -> String {
    let g = &t.name;
    let e = t.enum_name();
    let n_s = stacks.len();
    let all_stacks = stacks.join(", ");
    let stack_params: String = (0..n_s).map(|k| format!(", dilnavs{k}: element")).collect();
    let stack_list: String = (0..n_s).map(|k| format!("dilnavs{k}")).collect::<Vec<_>>().join(", ");
    let mut o = String::new();
    o.push_str(&format!("DilnavGen : Item {{\n    Connections {{\n        target: {g}\n"));
    for r in &t.routes {
        o.push_str(&format!("        onDilnav_{}: {{ dilnav_go_{}(", r.name, r.name));
        for i in 0..r.params.len() {
            o.push_str(&format!("a{i}, "));
        }
        o.push_str("mode, target) }\n");
    }
    o.push_str("        onDilnav_back: { dilnav_back() }\n    }\n    Item { Component.onCompleted: { dilnav_setup() } }\n");

    if place {
        o.push_str(&format!("    function dilnav_where(route: {e}) -> int {{\n        let s: element = {n}.placeOf(route)\n"));
        for (k, s) in stacks.iter().enumerate().skip(1) {
            o.push_str(&format!("        if s == {s} {{ return {k} }}\n"));
        }
        o.push_str("        return 0\n    }\n");
    }

    // The stacks' moves, by number: 0 push, 1 push without the slide, 2 pop back to
    // `index`, 3 the same without the slide, 4 that without telling the new top it came up
    // (a reload's), 5 tell it after all when no push followed on this stack.
    o.push_str("    function dilnav_op(k: int, op: int, page: element, index: int) {\n");
    for (k, s) in stacks.iter().enumerate() {
        o.push_str(&format!(
            "        if k == {k} {{\n            if op == 0 {{ {s}.push(page) }}\n            else if op == 1 {{ {s}.pushImmediate(page) }}\n            else if op == 2 {{ {s}.popToIndex(index) }}\n            else if op == 4 {{ if dilnav_quiet({s}, index) {{ {s}.settled() }} }}\n            else if op == 5 {{ dilnav_quiet_end({s}) }}\n            else if dilnav_pop_to({s}, index) {{ {s}.settled() }}\n        }}\n"
        ));
    }
    o.push_str("    }\n");
    o.push_str("    function dilnav_quiet(dilnavstack: element, dilnavindex: int) -> bool native {\n        let Some(dil_s) = dilnavstack else { return false };\n        return self.with_dispatch(|cx, d| rdil_ui::nav::stack_pop_to_quiet(cx, d, dil_s, dilnavindex));\n    }\n");
    o.push_str("    function dilnav_quiet_end(dilnavstack: element) native {\n        let Some(dil_s) = dilnavstack else { return };\n        self.with_dispatch(|cx, d| rdil_ui::nav::stack_quiet_end(cx, d, dil_s));\n    }\n");
    o.push_str("    function dilnav_pop_to(dilnavstack: element, dilnavindex: int) -> bool native {\n        let Some(dil_s) = dilnavstack else { return false };\n        return self.with_dispatch(|cx, d| rdil_ui::nav::stack_pop_to(cx, d, dil_s, dilnavindex));\n    }\n");

    // the setup: once, from the first frame or the first route
    o.push_str(&format!("    function dilnav_setup() {{ dilnav_setup_with({n}, {all_stacks}) }}\n"));
    o.push_str(&format!(
        "    function dilnav_setup_with(dilnavnav: element{stack_params}) native {{\n        let (Some(dil_nav), [{}]) = (dilnavnav, [{stack_list}]) else {{ return }};\n        rdil_ui::navigator::place(self.cx(), dil_nav, dil_nav);\n        if !rdil_ui::navigator::setup(self.cx(), dil_nav, {}, &[{}], {persist}, |cx, cur, dep| {{\n            {g}::set_current(cx, {e}::from_value(cur));\n            {g}::set_depth(cx, dep);\n        }}) {{\n            return;\n        }}\n",
        (0..n_s).map(|k| format!("Some(dil_s{k})")).collect::<Vec<_>>().join(", "),
        rs_str(g),
        (0..n_s).map(|k| format!("dil_s{k}")).collect::<Vec<_>>().join(", ")
    ));
    if persist {
        o.push_str(&format!(
            "        // what was up when the app was last here, opened again without the slide\n        let dil_lines = rdil_ui::navigator::saved(self.cx(), dil_nav);\n        for dil_l in dil_lines.split('\\n') {{\n            if !dil_l.is_empty() {{\n                {g}::fn_dilnav_replay(self.cx(), dil_l.to_string());\n            }}\n        }}\n"
        ));
    }
    o.push_str("    }\n");
    o.push_str(&format!("    function dilnav_back() {{ dilnav_back_with({n}) }}\n"));
    o.push_str("    function dilnav_back_with(dilnavnav: element) native {\n        let Some(dil_nav) = dilnavnav else { return };\n        self.with_dispatch(|cx, d| rdil_ui::navigator::back(cx, d, dil_nav));\n    }\n");
    // the bookkeeping every route uses
    o.push_str("    function dilnav_serves(dilnavnav: element, dilnavtarget: int) -> bool native {\n        return dilnavnav.is_none_or(|dil_nav| rdil_ui::navigator::serves(self.cx(), dil_nav, dilnavtarget));\n    }\n");
    o.push_str(&format!(
        "    function dilnav_built(dilnavnav: element{stack_params}) -> bool native {{\n        let dil_all = [{stack_list}].iter().all(|s| s.is_some_and(|s| rdil_ui::nav::stack_built(self.cx(), s)));\n        if let Some(dil_nav) = dilnavnav {{\n            rdil_ui::navigator::built(self.cx(), dil_nav, dil_all);\n        }}\n        return dil_all;\n    }}\n"
    ));
    o.push_str("    function dilnav_find(dilnavnav: element, dilnavpage: element) -> int native {\n        let (Some(dil_nav), Some(dil_page)) = (dilnavnav, dilnavpage) else { return -1 };\n        return rdil_ui::navigator::find(self.cx(), dil_nav, dil_page).map_or(-1, |(k, at)| k * 1_000_000 + at);\n    }\n");
    o.push_str("    function dilnav_opened(dilnavnav: element, dilnavroute: int, dilnavpage: element, dilnavk: int, dilnavmade: bool, dilnavline: string) native {\n        let (Some(dil_nav), Some(dil_page)) = (dilnavnav, dilnavpage) else { return };\n        rdil_ui::navigator::opened(self.cx(), dil_nav, dilnavroute, dil_page, dilnavk, dilnavmade.then_some(dil_page), dilnavline);\n    }\n");
    o.push_str("    function dilnav_made(dilnavnav: element) -> element native {\n        return dilnavnav.and_then(|dil_nav| rdil_ui::navigator::last_made(self.cx(), dil_nav));\n    }\n");
    o.push_str("    function dilnav_fresh(dilnavline: string, dilnavat: int) -> string native {\n        let mut dil_l = dilnavline;\n        if !dil_l.is_empty() {\n            dil_l.insert(dilnavat as usize, '+');\n        }\n        return dil_l;\n    }\n");

    for (ri, r) in t.routes.iter().enumerate() {
        let params: String = r.params.iter().enumerate().map(|(i, p)| format!("a{i}: {}, ", nav_dil_type(&p.ty))).collect();
        let args: String = (0..r.params.len()).map(|i| format!("a{i}, ")).collect();
        // the line a persisting Navigator writes for it
        if persist && !r.popup {
            o.push_str(&format!("    function dilnav_line_{}({}) -> string native {{\n        let mut dil_l = String::from({});\n", r.name, params.trim_end_matches(", "), rs_str(&r.name)));
            for i in 0..r.params.len() {
                o.push_str(&format!("        dil_l.push('\\t');\n        dil_l += &rdil_ui::navigator::text(&a{i});\n"));
            }
            o.push_str("        return dil_l;\n    }\n");
        }
        // a route served before its stacks are built (the link that started the app) is
        // held and asked again at the next frame's top, a few seconds' worth at most
        o.push_str(&format!(
            "    function dilnav_hold_{}(dilnavnav: element, {params}dilnavmode: int, dilnavtarget: int) native {{\n        let Some(dil_nav) = dilnavnav else {{ return }};\n        rdil_ui::navigator::hold(self.cx(), dil_nav, {}, std::boxed::Box::new(move |cx: &mut Cx| {g}::{}(cx, {}dilnavmode, dilnavtarget)));\n    }}\n",
            r.name,
            rs_str(&format!("{g}.{}", r.name)),
            // (the signal's emitter has the snake_case name rdilc gives every signal)
            crate::emit::snake(&format!("dilnav_{}", r.name)),
            (0..r.params.len()).map(|i| format!("a{i}, ")).collect::<String>()
        ));
        let writes = |to: &str, pad: &str| -> String {
            let mut s = String::new();
            for (i, p) in r.params.iter().enumerate() {
                s += &format!("{pad}{to}.{} = a{i}\n", p.name);
            }
            if routed[ri] {
                s += &format!("{pad}{to}.routed()\n");
            }
            s
        };
        let where_ = |pad: &str| if place { format!("{pad}let k: int = dilnav_where({e}.{})\n", r.name) } else { format!("{pad}let k: int = 0\n") };
        let page_maker = |popup: bool| -> String {
            // made into the stack's box: its properties, routed() or open(), then listed
            let ty = r.target.clone();
            let mut sets = String::new();
            for (i, p) in r.params.iter().enumerate() {
                sets += &format!(" dil_k.set_{}(cx, dil_c, a{i}.clone());", snake(&p.name).trim_start_matches("r#"));
            }
            // (routed() with the arguments, as a held page's; a popup is opened after)
            let routed_call = if routed[ri] { " dil_k.fn_routed(cx, dil_c, &mut NoUp);".to_string() } else { String::new() };
            let tail = if popup { " dil_k.fn_open(cx, dil_c, &mut NoUp);".to_string() } else { routed_call.clone() };
            let _ = file;
            format!(
                "        let (Some(dil_nav), Some(dil_s)) = (dilnavnav, dilnavstack) else {{ return false }};\n        let Some(dil_box) = rdil_ui::nav::stack_box(self.cx(), dil_s) else {{ return false }};\n        let dil_c = self.c;\n        let dil_new = {ty}::create(self.cx, Some(self.this.st.wake.clone()));\n        self.this.st.wake.mark();\n        dil_new.try_update(self.cx, |dil_k, cx| {{{sets}{} }});\n        let Some(dil_root) = self.this.dil_created.add(self.cx, dil_c, dil_new, dil_box, -1) else {{ return false }};\n        rdil_ui::navigator::made(self.cx(), dil_nav, dil_root);\n",
                if popup { routed_call.clone() } else { tail.clone() }
            ) + &if popup {
                format!("        // opened, and its entry gone with it when it closes\n        dil_new.try_update(self.cx, |dil_k, cx| {{{tail} }});\n        rdil_ui::navigator::opened_popup(self.cx(), dil_nav, {}, dil_root, dil_root);\n        return true;\n", r.value)
            } else {
                "        return true;\n".to_string()
            }
        };
        if r.popup || creatable[ri] {
            o.push_str(&format!("    function dilnav_make_{}(dilnavnav: element, dilnavstack: element, {params}) -> bool native {{\n{}    }}\n", r.name, page_maker(r.popup)).replace(", ) -> bool", ") -> bool"));
        }

        o.push_str(&format!("    function dilnav_go_{}({params}mode: int, target: int) {{\n", r.name));
        o.push_str(&format!("        // {} -> {}{}\n", r.name, r.target, held[ri].as_ref().map_or(", created on demand".to_string(), |h| format!(", held by {h}"))));
        o.push_str("        dilnav_setup()\n");
        o.push_str(&format!("        // another window's Navigator serves it\n        if !dilnav_serves({n}, target) {{ return }}\n"));
        o.push_str(&format!("        if !dilnav_built({n}, {all_stacks}) {{\n            dilnav_hold_{}({n}, {args}mode, target)\n            return\n        }}\n", r.name));
        if persist && !r.popup {
            o.push_str(&format!("        let line: string = dilnav_line_{}({})\n", r.name, args.trim_end_matches(", ")));
        } else {
            o.push_str("        let line: string = \"\"\n");
        }
        if r.popup {
            // over whatever page is up: made into the first stack's box (a popup draws in
            // the overlay wherever it is written)
            o.push_str(&format!("        dilnav_make_{}({n}, {}, {})\n    }}\n", r.name, stacks[0], args.trim_end_matches(", ")).replace(", )", ")"));
            continue;
        }
        if let Some(h) = &held[ri] {
            // mode 1 is `.push()` and 3 its persisted copy replayed: a fresh page, unless
            // none can be made
            o.push_str(&format!("        if {} {{\n", if creatable[ri] { "mode != 1 && mode != 3" } else { "true" }));
            o.push_str(&format!("            let found: int = dilnav_find({n}, {h})\n            let on: int = found >= 0 ? found / 1000000 : -1\n            let at: int = found >= 0 ? found % 1000000 : 0\n            if on >= 0 {{\n"));
            // `reload`: off its stack at once, with what was above it, then the arguments,
            // then on again with the slide -- unless it is the stack's first page, which
            // never leaves, or a replay, which slides nothing
            if r.reload > 0 || (r.reload < 0 && reload) {
                o.push_str(&format!("                if mode < 2 && at > 0 {{\n                    dilnav_op(on, 4, {h}, at - 1)\n"));
                o.push_str(&writes(h, "                    "));
                o.push_str(&where_("                    "));
                o.push_str(&format!("                    dilnav_op(k, 0, {h}, 0)\n                    dilnav_op(on, 5, {h}, 0)\n                    dilnav_opened({n}, {}, {h}, k, false, line)\n                    return\n                }}\n", r.value));
            }
            o.push_str(&writes(h, "                "));
            o.push_str(&format!("                dilnav_op(on, mode >= 2 ? 3 : 2, {h}, at)\n                dilnav_opened({n}, {}, {h}, on, false, line)\n                return\n            }}\n", r.value));
            o.push_str(&writes(h, "            "));
            o.push_str(&where_("            "));
            o.push_str(&format!("            dilnav_op(k, mode >= 2 ? 1 : 0, {h}, 0)\n            dilnav_opened({n}, {}, {h}, k, false, line)\n            return\n        }}\n", r.value));
        }
        if creatable[ri] {
            o.push_str(&where_("        "));
            let stack_at: String = if n_s == 1 { stacks[0].clone() } else { (1..n_s).rev().fold(stacks[0].clone(), |acc, k| format!("k == {k} ? {} : {acc}", stacks[k])) };
            o.push_str(&format!("        if !dilnav_make_{}({n}, {stack_at}, {}) {{ return }}\n", r.name, args.trim_end_matches(", ")).replace(", )", ")"));
            // a fresh copy of a held page is persisted as `name+`, so a replay makes a
            // fresh copy again instead of finding the held page
            let line = if held[ri].is_some() && persist { format!("dilnav_fresh(line, {})", r.name.len()) } else { "line".to_string() };
            o.push_str(&format!("        dilnav_op(k, mode >= 2 ? 1 : 0, dilnav_made({n}), 0)\n        dilnav_opened({n}, {}, dilnav_made({n}), k, true, {line})\n", r.value));
        }
        o.push_str("    }\n");
    }
    o.push_str("}\n");
    o
}

/// The generated text, parsed into the file's arena and moved into the component.
fn splice(file: &mut File, ci: usize, nav: ElemId, t: &NavFile, text: &str, d: &mut Diags) -> bool {
    let comp_name = file.components[ci].name.clone();
    let nav_loc = file.elem(nav).loc;
    let mut gd = Diags::new(&format!("{} (generated for {comp_name})", t.source));
    let toks = crate::lexer::lex(text, &mut gd, Default::default());
    let made = crate::parser::parse_into(&toks, &mut gd, false, crate::parser::NEST_COMPILING, &mut file.elements);
    if gd.failed() || made.components.len() != 1 || made.components[0].root.is_none() {
        for it in gd.items() {
            d.error(nav_loc, format!("internal: the Navigator's generated code: line {}: {}", it.loc.line, it.msg));
        }
        if nav_dump() {
            eprint!("{text}");
        }
        return false;
    }
    if nav_dump() {
        eprint!("{text}");
    }
    let gc = made.components.into_iter().next().expect("one");
    let groot = gc.root.expect("a root");
    // where the Navigator is written, its siblings get the Connections; the element
    // itself gets the setup handler
    let comp_root = file.components[ci].root.expect("a root");
    let holder = parent_of(file, comp_root, nav).unwrap_or(comp_root);
    let kids = file.elem(groot).children.clone();
    for ch in kids {
        if file.elem(ch).kind == "Item" {
            let hs = std::mem::take(&mut file.elem_mut(ch).handlers);
            for mut h in hs {
                h.loc = nav_loc;
                file.elem_mut(nav).handlers.push(h);
            }
            continue;
        }
        file.elem_mut(ch).loc = nav_loc;
        file.elem_mut(holder).children.push(ch);
    }
    for mut fd in gc.funcs {
        fd.loc = nav_loc;
        fd.native_line = if nav_loc.line > 0 { nav_loc.line } else { 1 };
        file.components[ci].funcs.push(fd);
    }
    true
}

/// Rewrites every `Navigator { routes: X ... }` the file's own components write into
/// what the generated code needs. Before sema; errors go to `d`. `notes` collects one line
/// per route saying what serves it (`rdilc --nav-notes`).
pub fn nav_lower(file: &mut File, cat: &NavCatalog, d: &mut Diags, notes: &mut Vec<String>) -> bool {
    let mut ok = true;
    for ci in 0..file.components.len() {
        let Some(root) = file.components[ci].root else { continue };
        let navs: Vec<ElemId> = all_in(file, root).into_iter().filter(|&e| file.elem(e).kind == "Navigator").collect();
        // imported, it was lowered where it is written; here only `routes:` goes, which
        // the control has no property for
        if file.components[ci].imported {
            for e in navs {
                if let Some(i) = file.elem(e).props.iter().position(|a| a.name == "routes") {
                    file.elem_mut(e).props.remove(i);
                }
            }
            continue;
        }
        // one per component: the lowering splices fixed names (dilnav_op, dilnav_setup,
        // ...) into the component
        if navs.len() > 1 {
            d.error(file.elem(navs[1]).loc, "a component holds one Navigator (one per app); give each its own component");
            ok = false;
            continue;
        }
        let mut l = Lowering { cat, notes };
        for e in navs {
            ok = l.one(file, ci, e, d) && ok;
        }
    }
    ok
}
