//! A call on something (dil_sema.cpp 33489..34118): global_method(), popup_in_item(),
//! method().

use super::blocks::clone_expr;
use super::declare::global_func_candidates;
use super::did_you_mean::did_you_mean;
use super::env::Env;
use super::lookup::find_id;
use super::member::{component_scope, find_block};
use super::methods::param;
use super::read_element::copy_handle_type;
use super::run::Sema;
use super::types::{builtin_named, is_canvas_ctx, is_date, is_regex_match, is_regexp};
use crate::ast::*;
use crate::parser::{type_is_number, type_name};

fn unknown(e: &mut Expr) -> Type {
    e.ty = Type::default();
    e.ty.clone()
}

fn set(e: &mut Expr, t: Type) -> Type {
    e.ty = t;
    e.ty.clone()
}

/// Whether `x` calls anything (a call, or a block that may).
fn calls(x: &Expr) -> bool {
    if x.kind == ExprKind::Call || x.kind == ExprKind::Stmts {
        return true;
    }
    x.a.iter().any(calls) || x.parts.iter().any(|p| p.expr.as_deref().is_some_and(calls)) || x.object.as_deref().is_some_and(calls)
}

impl Sema<'_> {
    fn find_id_env2(&self, f: &File, env: &Env, n: &str) -> Option<ElemId> {
        if !env.info {
            return None;
        }
        find_id(f, self.current_info.as_ref()?, n, env.elem)
    }

    /// Nav.go(2), Tr.t("key"): a call on a global's own function.
    pub fn global_method(&mut self, f: &mut File, e: &mut Expr, g: GlobalId, env: &mut Env) -> Type {
        // UI.settingsRequested(): a global's signal, emitted -- a singleton signal. It
        // runs every Connections handler that hears it at once, so like any emit it is a
        // handler's or a function's to do.
        let gd = &f.globals[g.idx()];
        if let Some(ki) = gd.signals.iter().position(|k| k.name == e.text) {
            let (gname, kname, ps) = (gd.name.clone(), gd.signals[ki].name.clone(), gd.signals[ki].params.clone());
            e.callee = Callee::GlobalSignal;
            e.global = Some(g);
            self.check_args(f, e, env, Some(&ps));
            if env.fn_ >= 0 {
                self.wrote(env, &format!("emits '{gname}.{kname}'"));
            } else if env.slot.is_some() || !env.info {
                self.d.error(e.loc, format!("a binding cannot emit '{gname}.{kname}'; emit it from a handler"));
            }
            return set(e, Type::of(TypeKind::Void));
        }

        if let Some(fi) = gd.funcs.iter().position(|x| x.name == e.text) {
            let fr = MemberRef { owner: Owner::Global(g), list: 0, index: fi as u32 };
            e.callee = Callee::GlobalFunction;
            e.global = Some(g);
            e.func = Some(fr);
            let fn_ = &f.globals[g.idx()].funcs[fi];
            let gname = f.globals[g.idx()].name.clone();
            // A route's arguments are what is opened, as written: a literal of another kind
            // is not converted, as it would be for any other call.
            // Nav.open() is what parses text.
            if f.globals[g.idx()].routes && fn_.name != "open" && !fn_.name.starts_with("dilnav") {
                for (i, x) in e.a.iter().enumerate().take(fn_.params.len()) {
                    let want = fn_.params[i].ty.kind;
                    let numeric = want == TypeKind::Int || want == TypeKind::Real;
                    if (x.kind == ExprKind::StringLit && (numeric || want == TypeKind::Bool)) || ((x.kind == ExprKind::Number || x.kind == ExprKind::BoolLit) && want == TypeKind::String) {
                        self.d.error(
                            x.loc,
                            format!(
                                "'{gname}.{}' takes {} as {}; a route's arguments are not converted (a link's text is {gname}.open(url)'s to parse)",
                                fn_.name,
                                fn_.params[i].name,
                                type_name(&fn_.params[i].ty)
                            ),
                        );
                    }
                }
            }
            let ps = fn_.params.clone();
            self.check_args(f, e, env, Some(&ps));
            let fn_ = &f.globals[g.idx()].funcs[fi];
            let (fname, ret, key_reads, has_reads, key_param, inputs) = (fn_.name.clone(), fn_.ret.clone(), fn_.key_reads, fn_.has_reads, fn_.key_param, fn_.global_inputs.clone());

            // No component in scope means this is a global's own binding (a derived
            // property's initializer calling another global's, or its own, function): it
            // records what it reads the same way a bare property read does, via
            // global_reads rather than a component Info's slot table -- there is no Info
            // here.
            if env.comp.is_none() {
                if key_reads {
                    self.d.error(e.loc, format!("'{gname}.{fname}' is a keyed reactive read (reads(key ...)), so only a component's binding can call it"));
                } else if !has_reads {
                    self.d.error(e.loc, format!("'{gname}.{fname}' is native C++ with no reads(...), so a global's binding cannot call it"));
                } else if env.global_reads.is_none() {
                    self.d.error(e.loc, format!("'{gname}.{fname}' cannot be called here"));
                } else {
                    for (ig, ip) in inputs {
                        self.note_global_read(env, ig, ip);
                    }
                }
                return set(e, ret);
            }

            if let Some(at) = env.slot
                && env.info
            {
                if key_reads {
                    // F4: the binding depends on the notify signal firing with exactly this
                    // call's key argument's value, not on every firing of it -- see
                    // keyed_slot(). A key only a delegate copy, a block's local or a
                    // function's parameter can say is not there where the component polls:
                    // such a call depends on every firing.
                    if key_param >= 0 && (key_param as usize) < e.a.len() {
                        let key = &e.a[key_param as usize];
                        let key = if component_scope(f, key) { Some(key.clone()) } else { None };
                        let s = self.keyed_slot(g, fr, key.as_ref());
                        self.slot_mut(at).deps.push(s);
                    }
                } else if has_reads {
                    for (ig, ip) in inputs {
                        let s = self.global_slot(ig, ip);
                        self.slot_mut(at).deps.push(s);
                    }
                } else if env.fn_ >= 0 {
                    // Inside a component function body: calling a writer global function
                    // marks *that* function a writer too, exactly as an assignment would.
                    self.wrote(env, &format!("calls '{gname}.{fname}', which is native C++ with no reads(...)"));
                } else {
                    self.d.error(e.loc, format!("'{gname}.{fname}' is native C++ with no reads(...), so a binding cannot call it; call it from a handler"));
                }
            } else if env.slot.is_some() && env.fn_ < 0 {
                // A binding with no Info to track a dependency in (should not arise in
                // practice; fail loudly rather than crash).
                self.d.error(e.loc, format!("'{gname}.{fname}' cannot be called here"));
            }
            return set(e, ret);
        }
        let m = format!("global '{}' has no function '{}'{}", gd.name, e.text, did_you_mean(&e.text, &global_func_candidates(gd)));
        self.d.error(e.loc, m);
        self.check_args(f, e, env, None);
        unknown(e)
    }

    /// `menu.popup(item, x, y)`, `menu.popup(item, point)`: see
    /// -
    pub fn popup_in_item(&mut self, f: &mut File, e: &mut Expr, env: &Env) -> bool {
        if e.text != "popup" || (e.a.len() != 2 && e.a.len() != 3) || e.a[0].kind != ExprKind::Ident || self.is_local_or_param(env, &e.a[0].text) {
            return false;
        }
        let mut item = e.a[0].text.clone();
        if item == "this" {
            let Some(el) = env.elem else { return false };
            if f.elem(el).id.is_empty() {
                self.scope_ids += 1;
                let x = f.elem_mut(el);
                x.id = format!("dilScope{}", self.scope_ids);
                super::lower::bump_id_generation();
                x.made_id = true;
            }
            item = f.elem(el).id.clone();
        } else if self.find_id_env2(f, env, &item).is_none() {
            return false;
        }
        let at = e.loc;
        let (px, py);
        if e.a.len() == 3 {
            px = std::mem::take(&mut e.a[1]);
            py = std::mem::take(&mut e.a[2]);
        } else if e.a[1].kind == ExprKind::Call && e.a[1].qual == "Dil" && e.a[1].text == "point" && e.a[1].a.len() == 2 {
            px = std::mem::take(&mut e.a[1].a[0]);
            py = std::mem::take(&mut e.a[1].a[1]);
        } else {
            // The point is read twice below, once for x and once for y: a call in it would
            // run twice (review 2026-11-08).
            if calls(&e.a[1]) {
                self.d.error(
                    e.a[1].loc,
                    "'popup' reads the point's x and y apart, and this point calls a function, which would run twice; put it in a let first, as in let p = f(); menu.popup(item, p)",
                );
            }
            let mut x = Expr::new(ExprKind::Member, at);
            x.text = "x".into();
            x.a.push(clone_expr(&e.a[1]));
            let mut y = Expr::new(ExprKind::Member, at);
            y.text = "y".into();
            y.a.push(std::mem::take(&mut e.a[1]));
            px = x;
            py = y;
        }
        let mapped = |coord: &str| {
            let mut obj = Expr::new(ExprKind::Ident, at);
            obj.text = item.clone();
            let mut call = Expr::new(ExprKind::Call, at);
            call.text = "mapToGlobal".into();
            call.qual = item.clone();
            call.object = Some(Box::new(obj));
            call.a.push(clone_expr(&px));
            call.a.push(clone_expr(&py));
            let mut m = Expr::new(ExprKind::Member, at);
            m.text = coord.into();
            m.a.push(call);
            m
        };
        e.a.clear();
        e.a.push(mapped("x"));
        e.a.push(mapped("y"));
        // Already on the screen: Menu's popup(x, y) reads its two numbers in the menu's
        // parent's coordinates, so the mapped point goes to the
        // screen-coordinate form underneath it.
        e.text = "dil_popupScreen".into();
        true
    }

    pub fn method(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        self.popup_in_item(f, e, env);

        // Dil.taskbarProgress.start() and its kin: compiled builtins over
        // dil::taskbar_progress, for an app that says dil_app(... TASKBAR_PROGRESS) --
        // which hands dilc --module taskbar.
        if let Some(o) = e.object.as_deref()
            && o.kind == ExprKind::Member
            && o.text == "taskbarProgress"
            && o.a.len() == 1
            && o.a[0].kind == ExprKind::Ident
            && o.a[0].text == "Dil"
            && !self.is_local_or_param(env, "Dil")
            && self.find_id_env2(f, env, "Dil").is_none()
        {
            e.object = None;
            e.qual = "$taskbarProgress".into();
            let what = format!("Dil.taskbarProgress.{}", e.text);
            let id = self.namespaced_builtin(&e.qual, &e.text);
            if id == Builtin::None {
                let m = format!("unknown builtin '{what}'{}", did_you_mean(&e.text, &self.builtin_candidates(&e.qual)));
                self.d.error(e.loc, m);
                self.check_args(f, e, env, None);
                return unknown(e);
            }
            if !crate::loader::settings().modules.iter().any(|m| m == "taskbar") {
                self.d.error(e.loc, format!("'{what}' needs the taskbar progress bar: add \"taskbar\" to `modules` in build.rs, with the `taskbar_progress` feature in Cargo.toml (DIL's TASKBAR_PROGRESS)"));
                self.check_args(f, e, env, None);
                return unknown(e);
            }
            return self.builtin_call(f, e, env, id, &what);
        }

        // Nav.book.push(42): the route, on a page of its own even when one is up,
        // which the .nav's global has as book_push.
        if e.text == "push"
            && let Some(o) = e.object.as_deref()
            && o.kind == ExprKind::Member
            && o.a.len() == 1
            && o.a[0].kind == ExprKind::Ident
            && !self.is_local_or_param(env, &o.a[0].text)
            && self.find_id_env2(f, env, &o.a[0].text).is_none()
            && let Some(g) = self.find_global(&o.a[0].text)
            && f.globals[g.idx()].routes
        {
            let mut o = e.object.take().expect("checked");
            e.text = format!("{}_push", o.text);
            e.object = Some(Box::new(o.a.remove(0)));
            e.qual = f.globals[g.idx()].name.clone();
        }

        // Nav.in(window).book(42): the route, served by the Navigator in that window,
        // which the .nav's global has as book_in.
        if let Some(o) = e.object.as_deref()
            && o.kind == ExprKind::Call
            && o.text == "in"
            && o.a.len() == 1
        {
            let mut gname = o.qual.clone();
            if gname.is_empty()
                && let Some(oo) = o.object.as_deref()
                && oo.kind == ExprKind::Ident
            {
                gname = oo.text.clone();
            }
            if !gname.is_empty()
                && !self.is_local_or_param(env, &gname)
                && self.find_id_env2(f, env, &gname).is_none()
                && let Some(g) = self.find_global(&gname)
                && f.globals[g.idx()].routes
            {
                let mut o = e.object.take().expect("checked");
                let win = o.a.remove(0);
                e.a.insert(0, win);
                e.text += "_in";
                let mut nav = Expr::new(ExprKind::Ident, o.loc);
                nav.text = f.globals[g.idx()].name.clone();
                e.object = Some(Box::new(nav));
                e.qual = f.globals[g.idx()].name.clone();
            }
        }

        // `card.closed.connect(onClosed)`, and `picked.connect(f)` on the component's own
        // signal.
        let okind = e.object.as_deref().map(|o| o.kind);
        if (e.text == "connect" || e.text == "disconnect") && okind == Some(ExprKind::Member) {
            return self.connect_call(f, e, env);
        }
        if (e.text == "connect" || e.text == "disconnect")
            && okind == Some(ExprKind::Ident)
            && let Some(c) = env.comp
        {
            let on = e.object.as_deref().expect("checked").text.clone();
            if !self.is_local_or_param(env, &on) && self.find_id_env2(f, env, &on).is_none() && f.components[c.idx()].callbacks.iter().any(|k| k.name == on) {
                return self.connect_call(f, e, env);
            }
        }

        // `selected.remove(0)`, `vm.items.get(i)`.
        if let Some((dm, bit)) = self.group_ref(f, e.object.as_deref().expect("a method's object"), env) {
            return self.group_method(f, e, dm, bit, env);
        }

        // `chip.Drag.drop()`: an element, then the group, then the method.
        {
            let o = e.object.as_deref().expect("a method's object");
            if o.kind == ExprKind::Member && o.text == "Drag" && !o.a.is_empty() && o.a[0].kind == ExprKind::Ident && !self.is_local_or_param(env, &o.a[0].text) {
                let q = o.a[0].text.clone();
                let mut on = if q == "parent" { env.elem.and_then(|x| f.elem(x).parent) } else { self.find_id_env2(f, env, &q) };
                if on.is_none()
                    && let Some(c) = env.comp
                {
                    let cc = &f.components[c.idx()];
                    if q == cc.name || cc.root.is_some_and(|r| f.elem(r).has_id(&q)) {
                        on = cc.root;
                    }
                }
                if let Some(on) = on {
                    return self.drag_method(f, e, on, env);
                }
            }
        }

        // An element's own: a Timer's start, stop and restart.
        if okind == Some(ExprKind::Ident) && !self.is_local_or_param(env, &e.qual) {
            let on = if e.qual == "parent" { env.elem.and_then(|x| f.elem(x).parent) } else { self.find_id_env2(f, env, &e.qual) };

            // `cell.hit()`: a function written on an element of a repeated block, called
            // qualified from inside that block's copy -- its body inlined, as the
            // unqualified call is (dilc review 2026-10-19 S2-13).
            if let Some(on) = on
                && let Some(fi) = f.elem(on).repeat_funcs.iter().position(|x| x.name == e.text)
            {
                let own = f.elem(on).owning_repeat;
                let mut inside = false;
                let mut r = env.elem.and_then(|x| f.elem(x).owning_repeat);
                while let Some(x) = r {
                    inside = inside || Some(x) == own;
                    r = f.elem(x).owning_repeat;
                }
                if !inside && own.is_some() {
                    self.d.error(
                        e.loc,
                        format!("'{0}' is inside a repeated block, one per copy, so '{0}.{1}()' can only be called from inside that block", e.qual, e.text),
                    );
                    self.check_args(f, e, env, None);
                    return unknown(e);
                }
                e.object = None;
                // The body where it is written (`on`); the arguments where the call is --
                // they were read on `on` too, so `cell.f(index, height)` from a nested
                // block passed the outer copy's index and height (2026-11-28).
                let fr = MemberRef { owner: Owner::Elem(on), list: 2, index: fi as u32 };
                return self.inline_call(f, e, env, fr, Some(on));
            }
            if let Some(on) = on {
                return self.element_method(f, e, on, env);
            }

            // A Repeater's itemAt(i): the copy at i, as a handle to what it makes, which
            // names nothing out of range.
            if env.info
                && e.text == "itemAt"
                && let Some(blk) = self.current_info.as_ref().and_then(|i| find_block(f, i, &e.qual))
            {
                e.callee = Callee::ElementMethod;
                e.ref_elem = Some(blk);
                e.ref_what = b'I';
                let ps = vec![param("index", Type::of(TypeKind::Int))];
                self.check_args(f, e, env, Some(&ps));
                let rcs = f.elem(blk).repeat_count_slot;
                if let Some(at) = env.slot
                    && rcs >= 0
                {
                    self.slot_mut(at).deps.push(rcs);
                }
                return set(e, copy_handle_type(f, blk));
            }

            // A global's own function: Nav.go(2), Tr.t("key"). An element id of the same
            // name already won above, exactly like Platform and friends are shadowed by an
            // app's own `global Platform`.
            if let Some(g) = self.find_global(&e.qual) {
                return self.global_method(f, e, g, env);
            }
        }

        let mut sub = env.clone();
        sub.length = false;
        let mut o = e.object.take().expect("a method's object");
        let lt = self.check(f, &mut o, &mut sub, Type::default());
        e.object = Some(o);

        // Through a handle.
        if lt.kind == TypeKind::Handle {
            return self.handle_method(f, e, env, &lt);
        }

        // Through a pointer to a native object: `profileModel.loadProfile(id)`.
        if lt.kind == TypeKind::Native {
            return self.native_pointer_method(f, e, env, &lt);
        }

        // A Locale's names (Dil.locale(name).monthName(0, Locale.LongFormat)): a Locale is
        // its name, a string, to DIL.
        if lt.kind == TypeKind::String && matches!(e.text.as_str(), "monthName" | "standaloneMonthName" | "dayName" | "standaloneDayName") {
            let id = match e.text.as_str() {
                "monthName" => Builtin::LocaleMonthName,
                "standaloneMonthName" => Builtin::LocaleStandaloneMonthName,
                "dayName" => Builtin::LocaleDayName,
                _ => Builtin::LocaleStandaloneDayName,
            };
            let what = format!("Locale.{}", e.text);
            return self.builtin_call(f, e, env, id, &what);
        }

        // A string's or a number's own functions.
        if lt.kind == TypeKind::String {
            let id = self.string_builtin(&e.text);
            if id == Builtin::None {
                let m = format!("a string has no function '{}'{}", e.text, did_you_mean(&e.text, &self.string_candidates()));
                self.d.error(e.loc, m);
                self.check_args(f, e, env, None);
                return unknown(e);
            }
            let what = e.text.clone();
            return self.builtin_call(f, e, env, id, &what);
        }
        if type_is_number(&lt) {
            match e.text.as_str() {
                "toFixed" => return self.builtin_call(f, e, env, Builtin::ToFixed, "toFixed"),
                "toLocaleString" => return self.builtin_call(f, e, env, Builtin::ToLocaleString, "toLocaleString"),
                "toString" => return self.builtin_call(f, e, env, Builtin::NumberToString, "toString"),
                _ => {}
            }
            self.d.error(e.loc, format!("a number has no function '{}'; it has toFixed, toLocaleString and toString", e.text));
            self.check_args(f, e, env, None);
            return unknown(e);
        }

        // A regular expression's own: re.test(s), re.exec(s).
        if is_regexp(f, &lt) {
            match e.text.as_str() {
                "test" => return self.builtin_call(f, e, env, Builtin::RegexTest, "test"),
                "exec" => return self.builtin_call(f, e, env, Builtin::RegexExec, "exec"),
                _ => {}
            }
            self.d.error(
                e.loc,
                format!(
                    "a regexp has no function '{}'; it has test(s) and exec(s), and a string has match(re), matchAll(re), search(re), replace(re, s) and split(re)",
                    e.text
                ),
            );
            self.check_args(f, e, env, None);
            return unknown(e);
        }
        // A match's group by name: m.group("year").
        if is_regex_match(f, &lt) {
            if e.text == "group" {
                return self.builtin_call(f, e, env, Builtin::RegexGroup, "group");
            }
            self.d.error(e.loc, format!("a match has no function '{}'; it has group(name), and m[i], m.index, m.input, m.length and m.groups.<name>", e.text));
            self.check_args(f, e, env, None);
            return unknown(e);
        }

        let elem = lt.elem.as_deref().cloned();
        // xs.get(i): xs[i], as a nested ListModel role is read in a .dil.
        if lt.kind == TypeKind::List && elem.is_some() && e.text == "get" && e.a.len() == 1 {
            let list = *e.object.take().expect("checked");
            let at = e.a.remove(0);
            e.a.clear();
            e.kind = ExprKind::Index;
            e.text.clear();
            e.a.push(list);
            e.a.push(at);
            return self.index_expr(f, e, env);
        }

        if lt.kind == TypeKind::List && elem.is_some() {
            // xs.join(", "): any list of values that can be written out.
            // xs.concat(ys): JavaScript's, a new list of both, any element type.
            // xs.indexOf(v), xs.includes(v): a list of values, searched with ==.
            match e.text.as_str() {
                "join" => return self.builtin_call(f, e, env, Builtin::Join, "join"),
                "concat" => return self.builtin_call(f, e, env, Builtin::ListConcat, "concat"),
                "indexOf" => return self.builtin_call(f, e, env, Builtin::ListIndexOf, "indexOf"),
                "includes" => return self.builtin_call(f, e, env, Builtin::ListIncludes, "includes"),
                _ => {}
            }
        }
        // m.contains(k), m.keys(): read-only, so builtins rather than the
        // mutating ListMethod path below (m.remove(k) is).
        if lt.kind == TypeKind::Map && lt.key.is_some() && (e.text == "contains" || e.text == "keys") {
            let (id, what) = if e.text == "contains" { (Builtin::MapContains, "contains") } else { (Builtin::MapKeys, "keys") };
            return self.builtin_call(f, e, env, id, what);
        }

        // A CanvasContext's own functions (F2, an app's port; all of them in the graphics work),
        // and a gradient's addColorStop -- on the gradient, or on the style holding it.
        if is_canvas_ctx(f, &lt) {
            return self.canvas_call(f, e, env, false);
        }
        if builtin_named(&lt, "canvasgradient") || builtin_named(&lt, "canvasstyle") {
            return self.canvas_call(f, e, env, true);
        }

        // A date's own functions.
        if is_date(f, &lt) {
            let id = self.date_builtin(&e.text);
            if id == Builtin::None {
                self.d.error(
                    e.loc,
                    format!(
                        "a date has no function '{}'; it has getFullYear, getMonth (from 0), getDate, getDay (0 is Sunday), getHours, getMinutes, getSeconds, getMilliseconds, getTime, isValid, dayOfYear, weekNumber, weekYear, daysInMonth, isLeapYear; addDays, addMonths, addYears, addHours, addMinutes, addSecs, addMSecs; withYear, withMonth, withDate, withTime; startOf/endOf Day, Week, Month and Year; daysTo, monthsTo, yearsTo, secsTo, msecsTo, sameDay; toZone, withZone, toUTC, toLocalTime, timeZoneId, utcOffset, getTimezoneOffset, isDaylightTime; toISOString and toRelative",
                        e.text
                    ),
                );
                self.check_args(f, e, env, None);
                return unknown(e);
            }
            let what = e.text.clone();
            return self.builtin_call(f, e, env, id, &what);
        }

        // A model<T> is changed by the C++ that owns it.
        if lt.kind == TypeKind::Model
            && let Some(row) = elem.clone()
        {
            if e.text == "get" {
                return self.model_get(f, e, env, &row);
            }
            self.d.error(e.loc, "a model<T> is changed by the C++ that owns it; DIL reads it with count and get(i)");
            self.check_args(f, e, env, None);
            return unknown(e);
        }

        if lt.kind == TypeKind::List
            && let Some(el) = elem
        {
            let mut params = Vec::new();
            e.callee = Callee::ListMethod;
            // JavaScript's push(v), with one value: append.
            if e.text == "push" && e.a.len() == 1 {
                e.text = "append".into();
            }
            // ...and with none or several it is still the list's own, called wrongly: it was
            // "a list has no method 'push'; it has append (push)" (dilc review 2027-01-01).
            if e.text == "push" {
                self.d.error(e.loc, "'push' takes one value, as in xs.push(v) -- it is append; add several one by one");
                self.check_args(f, e, env, None);
                e.callee = Callee::None;
                return unknown(e);
            }
            match e.text.as_str() {
                "append" => params.push(param("value", el)),
                "removeAt" => params.push(param("index", Type::of(TypeKind::Int))),
                // xs.insert(i, v): v becomes xs[i], what was there and after it moves up
                // one; i == length is append.
                "insert" => params.extend([param("index", Type::of(TypeKind::Int)), param("value", el)]),
                "clear" => {}
                _ => {
                    // Said once: checking the arguments against no parameters went on to
                    // "takes 0 argument(s)", an arrow's own made-up name as an unknown one,
                    // and "returns nothing" (dilc review 2026-10-28).
                    const LOOPS: &[&str] = &["map", "filter", "forEach", "some", "every", "find", "findIndex", "reduce", "flatMap", "sort"];
                    let tail = if LOOPS.contains(&e.text.as_str()) { "; DIL passes no functions around, so write the loop: for (x of xs) { ... }" } else { "" };
                    self.d.error(
                        e.loc,
                        format!("a list has no method '{}'; it has append (push), insert, removeAt, clear, get, join, concat, indexOf, includes and length{tail}", e.text),
                    );
                    e.callee = Callee::None;
                    return unknown(e);
                }
            }
            self.check_args(f, e, env, Some(&params));
            return set(e, Type::of(TypeKind::Void));
        }

        // m.remove(k): the mutating half of contains/keys above, `delete
        // m[k]`'s call form -- same path-write shape as a list's removeAt (dil_emit.cpp's
        // path_write() dispatches on the method name, not the container type).
        if lt.kind == TypeKind::Map
            && let Some(key) = lt.key.as_deref().cloned()
        {
            let mut params = Vec::new();
            e.callee = Callee::ListMethod;
            if e.text == "remove" {
                params.push(param("key", key));
            } else {
                self.d.error(e.loc, format!("a map has no method '{}'; it has contains, keys and remove", e.text));
                e.callee = Callee::None;
            }
            self.check_args(f, e, env, Some(&params));
            return set(e, Type::of(TypeKind::Void));
        }

        if lt.kind != TypeKind::Unknown {
            self.d.error(e.loc, format!("a {} has no method '{}'", type_name(&lt), e.text));
        }
        self.check_args(f, e, env, None);
        unknown(e)
    }
}
