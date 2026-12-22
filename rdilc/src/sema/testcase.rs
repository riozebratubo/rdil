//! A TestCase's own (dil_sema.cpp 28487..29021): lower_spies(), resolve_spies(),
//! test_target(), target_args(), touch_root(), touch_chain(), testcase_special(),
//! check_testcase() -- DIL Test: SignalSpy elements, typed targets
//! and touchEvent(...) chains. id_path() and find_in_tree() are in views.rs.

use super::did_you_mean::did_you_mean;
use super::env::Env;
use super::lookup::find_id;
use super::lower::bump_id_generation;
use super::methods::find_func;
use super::run::Sema;
use super::views::{find_in_tree, id_path};
use crate::ast::*;
use crate::parser::{type_is_number, type_name};

fn is_spy_builtin(b: Builtin) -> bool {
    matches!(b, Builtin::TcSpyCount | Builtin::TcSpyValid | Builtin::TcSpyClear | Builtin::TcSpyWait | Builtin::TcSpyArg | Builtin::TcSpyName)
}

impl Sema<'_> {
    /// `SignalSpy { id: spy; target: c; signalName: "clicked" }`: taken out of the tree into
    /// Component::spies -- it is no item, only a recorder the generated TestCase holds.
    pub fn lower_spies(&mut self, f: &mut File, c: CompId, e: ElemId) {
        let mut i = 0;
        while i < f.elem(e).children.len() {
            let ch = f.elem(e).children[i];
            if f.elem(ch).kind != "SignalSpy" {
                self.lower_spies(f, c, ch);
                i += 1;
                continue;
            }
            let chx = f.elem(ch);
            if f.components[c.idx()].base != "TestCase" {
                self.d.error(chx.loc, "a SignalSpy belongs in a TestCase");
            }
            let mut sp = SpyDecl { loc: chx.loc, id: chx.id.clone(), ..SpyDecl::default() };
            bump_id_generation();
            if sp.id.is_empty() {
                self.d.error(chx.loc, "a SignalSpy needs an id, which its reads go through, as in SignalSpy { id: spy; target: counter; signalName: \"clicked\" }");
            }
            for a in &chx.props {
                let Some(v) = a.value.as_deref() else { continue };
                if a.name == "target" {
                    if !id_path(v, &mut sp.target) {
                        self.d.error(a.loc, "'target' names an instance by its id, as in target: counter, or one inside it, as in target: card.inner");
                    }
                } else if a.name == "signalName" || a.name == "signal" {
                    if v.kind == ExprKind::StringLit || (a.name == "signal" && v.kind == ExprKind::Ident) {
                        sp.signal = v.text.clone();
                    } else {
                        self.d.error(a.loc, "'signalName' is written literally, as in signalName: \"clicked\"");
                    }
                } else {
                    self.d.error(a.loc, format!("a SignalSpy has 'target' and 'signalName', not '{}'", a.name));
                }
            }
            if sp.signal.is_empty() {
                self.d.error(chx.loc, "a SignalSpy needs the signal it listens to, as in signalName: \"clicked\"");
            }
            if !chx.children.is_empty() {
                self.d.error(chx.loc, "a SignalSpy holds nothing");
            }
            f.components[c.idx()].spies.push(sp);
            f.elem_mut(e).children.remove(i);
        }
    }

    /// What each spy listens to, and the signal's parameter types, before the functions
    /// that read it are checked.
    pub fn resolve_spies(&mut self, f: &mut File, c: CompId) {
        for si in 0..f.components[c.idx()].spies.len() {
            let sp = &f.components[c.idx()].spies[si];
            if sp.id.is_empty() || sp.signal.is_empty() {
                continue;
            }
            let (loc, id, target, signal) = (sp.loc, sp.id.clone(), sp.target.clone(), sp.signal.clone());
            let info = self.current_info.as_ref().expect("an Info");
            if find_id(f, info, &id, None).is_some() {
                self.d.error(loc, format!("'{id}' is already an element's id"));
            }
            if f.components[c.idx()].spies[..si].iter().any(|o| o.id == id) {
                self.d.error(loc, format!("two SignalSpys are called '{id}'"));
            }

            let mut tc = c;
            let mut ok = true;
            let mut path = String::new();
            for (k, step) in target.iter().enumerate() {
                if k > 0 {
                    path.push('.');
                }
                path += step;
                let info = self.current_info.as_ref().expect("an Info");
                let el = if k == 0 { find_id(f, info, &target[0], None) } else { f.components[tc.idx()].root.and_then(|r| find_in_tree(f, r, step)) };
                let Some(ic) = el.and_then(|x| f.elem(x).instance_of) else {
                    let tail = if el.is_some() { "" } else { " (no element has that id)" };
                    self.d.error(loc, format!("a SignalSpy's target '{path}' is not an instance of a component{tail}"));
                    ok = false;
                    break;
                };
                if f.elem(el.expect("checked")).owning_repeat.is_some() {
                    self.d.error(loc, format!("'{path}' is one per copy of a repeated block, so a SignalSpy cannot name one of them"));
                    ok = false;
                    break;
                }
                tc = ic;
            }
            if !ok {
                continue;
            }

            let tcomp = &f.components[tc.idx()];
            let names: Vec<String> = tcomp.callbacks.iter().map(|k| k.name.clone()).collect();
            let Some(cb) = tcomp.callbacks.iter().rev().find(|k| k.name == signal) else {
                let m = format!("'{}' has no signal '{signal}'{}", tcomp.name, did_you_mean(&signal, &names));
                self.d.error(loc, m);
                continue;
            };
            let params: Vec<Type> = cb.params.iter().map(|p| p.ty.clone()).collect();
            let sp = &mut f.components[c.idx()].spies[si];
            sp.params.extend(params);
            sp.resolved = true;
        }
    }

    /// A target of a test action written as an element -- `tap(save)`, `tap(card.save)` --
    /// becomes the selector `#save`, `#card/save`, which the harness resolves through the id
    /// tables. A string is left alone, as is anything that names no element (the ordinary
    /// check has its say).
    pub fn test_target(&mut self, f: &File, a: &mut Expr, env: &Env) {
        let mut path = Vec::new();
        if a.kind == ExprKind::StringLit || !id_path(a, &mut path) {
            return;
        }
        if self.is_local_or_param(env, &path[0]) || !env.info {
            return;
        }
        let Some(el) = self.current_info.as_ref().and_then(|i| find_id(f, i, &path[0], env.elem)) else { return };
        if f.elem(el).owning_repeat.is_some() {
            self.d.error(a.loc, format!("'{}' is one element per copy of a repeated block; name one copy with a selector instead, as in \"Label:nth(2)\"", path[0]));
            return;
        }
        let mut sel = format!("#{}", path[0]);
        let mut tc = f.elem(el).instance_of;
        for k in 1..path.len() {
            let Some(t) = tc else {
                self.d.error(a.loc, format!("'{}' is not an instance of a component, so nothing inside it has an id to name", path[k - 1]));
                return;
            };
            let tcomp = &f.components[t.idx()];
            let Some(inn) = tcomp.root.and_then(|r| find_in_tree(f, r, &path[k])) else {
                self.d.error(a.loc, format!("'{}' has no element '{}'", tcomp.name, path[k]));
                return;
            };
            if f.elem(inn).owning_repeat.is_some() {
                self.d.error(a.loc, format!("'{}' is one per copy of a repeated block in '{}'; name one copy with a selector instead", path[k], tcomp.name));
                return;
            }
            sel += &format!("/{}", path[k]);
            tc = f.elem(inn).instance_of;
        }
        let mut lit = Expr::new(ExprKind::StringLit, a.loc);
        lit.text = sel;
        *a = lit;
    }

    /// A target first, then arguments of the given types, of which the first `least - 1` are
    /// required: mouseClick(target, x, y, button, ...).
    pub fn target_args(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, what: &str, least: usize, rest: &[Type]) {
        let n = e.a.len();
        let most = 1 + rest.len();
        if n < least || n > most {
            self.d.error(e.loc, format!("'{what}' takes {least} to {most} argument(s) -- a target first -- got {n}"));
        }
        if n >= 1 {
            self.test_target(f, &mut e.a[0], env);
            let mut sub = env.clone();
            sub.length = false;
            let got = self.check(f, &mut e.a[0], &mut sub, Type::of(TypeKind::String));
            let at = e.a[0].loc;
            self.require_assignable(f, &got, &Type::of(TypeKind::String), at, &format!("'{what}''s target"));
        }
        for (k, t) in rest.iter().enumerate() {
            let i = k + 1;
            if i >= n {
                break;
            }
            let mut sub = env.clone();
            sub.length = false;
            let got = self.check(f, &mut e.a[i], &mut sub, t.clone());
            let at = e.a[i].loc;
            if t.kind == TypeKind::Real {
                if !type_is_number(&got) && got.kind != TypeKind::Unknown {
                    self.d.error(at, format!("'{what}' needs a number here, not {}", type_name(&got)));
                }
            } else {
                self.require_assignable(f, &got, t, at, &format!("an argument of '{what}'"));
            }
        }
    }

    pub fn touch_root(&self, e: &Expr, env: &Env) -> bool {
        let mut x = e.object.as_deref();
        while let Some(y) = x
            && y.kind == ExprKind::Call
            && y.object.is_some()
        {
            x = y.object.as_deref();
        }
        x.is_some_and(|x| x.kind == ExprKind::Call && x.object.is_none() && x.qual.is_empty() && x.text == "touchEvent") && !self.is_local_or_param(env, "touchEvent")
    }

    /// `touchEvent(t).press(0, t, x, y).move(...).release(...).commit()`.
    pub fn touch_chain(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) {
        let mut o = e.object.take().expect("a chain's object");
        if o.object.is_some() {
            self.touch_chain(f, &mut o, env);
        } else {
            self.call(f, &mut o, env); // touchEvent(...) itself
        }
        e.object = Some(o);

        let n = e.a.len();
        let num = |s: &mut Sema, f: &mut File, e: &mut Expr, env: &Env, i: usize, t: TypeKind| {
            if i >= n {
                return;
            }
            let mut sub = env.clone();
            sub.length = false;
            let got = s.check(f, &mut e.a[i], &mut sub, Type::of(t));
            let at = e.a[i].loc;
            if t == TypeKind::Real && !type_is_number(&got) && got.kind != TypeKind::Unknown {
                s.d.error(at, "a touch point's position is a number");
            } else if t != TypeKind::Real {
                let what = format!("an argument of '{}'", e.text);
                s.require_assignable(f, &got, &Type::of(t), at, &what);
            }
        };
        match e.text.as_str() {
            "press" | "move" | "release" => {
                if !(2..=4).contains(&n) {
                    self.d.error(e.loc, format!("'{}' takes a touch id, a target and, optionally, x and y, as in press(0, area, 10, 20)", e.text));
                }
                num(self, f, e, env, 0, TypeKind::Int);
                if n >= 2 {
                    self.test_target(f, &mut e.a[1], env);
                    num(self, f, e, env, 1, TypeKind::String);
                }
                num(self, f, e, env, 2, TypeKind::Real);
                num(self, f, e, env, 3, TypeKind::Real);
            }
            "stationary" => {
                if n != 1 {
                    self.d.error(e.loc, "'stationary' takes a touch id");
                }
                num(self, f, e, env, 0, TypeKind::Int);
            }
            "commit" => {
                if n != 0 {
                    self.d.error(e.loc, "'commit' takes no arguments");
                }
            }
            _ => self.d.error(e.loc, format!("a touch sequence has press, move, release, stationary and commit, not '{}'", e.text)),
        }
        e.callee = Callee::Builtin;
        e.builtin = Builtin::TcTouchStep;
        e.ty = Type::of(TypeKind::Void);
    }

    /// A SignalSpy's reads -- spy.count, spy.valid, spy.signalName,
    /// spy.signalArguments[i][j] (typed by the signal's j-th parameter, j written
    /// literally), spy.signalArguments.length, spy.clear(), spy.wait(ms) -- and touchEvent
    /// chains, rewritten as built-in calls.
    pub fn testcase_special(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Option<Type> {
        if e.kind == ExprKind::Call && e.callee == Callee::Builtin && (is_spy_builtin(e.builtin) || e.builtin == Builtin::TcTouchStep) {
            return Some(e.ty.clone()); // done already
        }
        if e.kind == ExprKind::Call && e.object.is_some() && self.touch_root(e, env) {
            self.touch_chain(f, e, env);
            return Some(Type::of(TypeKind::Void));
        }
        let c = env.comp.expect("a TestCase");
        if f.components[c.idx()].spies.is_empty() {
            return None;
        }

        let spy_of = |s: &Sema, x: &Expr| -> Option<usize> {
            if x.kind != ExprKind::Ident || !x.qual.is_empty() || s.is_local_or_param(env, &x.text) {
                return None;
            }
            f.components[c.idx()].spies.iter().position(|sp| sp.id == x.text)
        };
        let make = |e: &mut Expr, b: Builtin, name: &str, id: &str, args: Vec<Expr>, t: Type| -> Option<Type> {
            let mut w = Expr::new(ExprKind::Call, e.loc);
            w.text = name.into();
            w.qual = id.into();
            w.callee = Callee::Builtin;
            w.builtin = b;
            w.a = args;
            w.ty = t.clone();
            *e = w;
            Some(t)
        };
        let int_arg = |s: &mut Sema, f: &mut File, x: &mut Expr, what: &str| {
            let mut sub = env.clone();
            sub.length = false;
            let got = s.check(f, x, &mut sub, Type::of(TypeKind::Int));
            s.require_assignable(f, &got, &Type::of(TypeKind::Int), x.loc, what);
        };

        // spy.signalArguments[i][j]
        if e.kind == ExprKind::Index && e.a.len() == 2 && e.a[0].kind == ExprKind::Index && e.a[0].a.len() == 2 {
            let m = &e.a[0].a[0];
            if m.kind == ExprKind::Member
                && m.text == "signalArguments"
                && m.a.len() == 1
                && let Some(si) = spy_of(self, &m.a[0])
            {
                let mut i = std::mem::take(&mut e.a[0].a[1]);
                let mut j = std::mem::take(&mut e.a[1]);
                int_arg(self, f, &mut i, "an emission's index");
                let sp = f.components[c.idx()].spies[si].clone();
                let mut t = Type::default();
                if j.kind != ExprKind::Number || !j.is_int {
                    self.d.error(j.loc, "an argument's index is written literally, as in signalArguments[0][1], so its type is known");
                } else if sp.resolved {
                    let jj = j.num as i32;
                    if jj < 0 || jj as usize >= sp.params.len() {
                        self.d.error(j.loc, format!("'{}' has {} argument(s); there is no argument {jj}", sp.signal, sp.params.len()));
                    } else {
                        t = sp.params[jj as usize].clone();
                    }
                }
                j.ty = Type::of(TypeKind::Int);
                return make(e, Builtin::TcSpyArg, "signalArguments", &sp.id, vec![i, j], t);
            }
        }

        if e.kind == ExprKind::Member && e.a.len() == 1 {
            // spy.signalArguments.length
            let b = &e.a[0];
            if e.text == "length"
                && b.kind == ExprKind::Member
                && b.text == "signalArguments"
                && b.a.len() == 1
                && let Some(si) = spy_of(self, &b.a[0])
            {
                let id = f.components[c.idx()].spies[si].id.clone();
                return make(e, Builtin::TcSpyCount, "count", &id, Vec::new(), Type::of(TypeKind::Int));
            }
            if let Some(si) = spy_of(self, &e.a[0]) {
                let id = f.components[c.idx()].spies[si].id.clone();
                match e.text.as_str() {
                    "count" => return make(e, Builtin::TcSpyCount, "count", &id, Vec::new(), Type::of(TypeKind::Int)),
                    "valid" => return make(e, Builtin::TcSpyValid, "valid", &id, Vec::new(), Type::of(TypeKind::Bool)),
                    "signalName" => return make(e, Builtin::TcSpyName, "signalName", &id, Vec::new(), Type::of(TypeKind::String)),
                    "signalArguments" => self.d.error(
                        e.loc,
                        format!("read one argument at a time, as in {id}.signalArguments[0][0], or how many emissions there were, as in {id}.count"),
                    ),
                    _ => self.d.error(e.loc, format!("a SignalSpy has count, valid, signalName, signalArguments, clear() and wait(), not '{}'", e.text)),
                }
                return Some(Type::default());
            }
        }

        if e.kind == ExprKind::Call
            && let Some(si) = e.object.as_deref().and_then(|o| spy_of(self, o))
        {
            let id = f.components[c.idx()].spies[si].id.clone();
            let mut args = std::mem::take(&mut e.a);
            if e.text == "clear" {
                if !args.is_empty() {
                    self.d.error(e.loc, "'clear' takes no arguments");
                }
                return make(e, Builtin::TcSpyClear, "clear", &id, Vec::new(), Type::of(TypeKind::Void));
            }
            if e.text == "wait" {
                if args.len() > 1 {
                    self.d.error(e.loc, "'wait' takes a timeout in ms, or nothing for 5000");
                }
                if let Some(a0) = args.first_mut() {
                    int_arg(self, f, a0, "'wait''s timeout");
                }
                return make(e, Builtin::TcSpyWait, "wait", &id, args, Type::of(TypeKind::Bool));
            }
            self.d.error(e.loc, format!("a SignalSpy has clear() and wait(), not '{}()'", e.text));
            return Some(Type::default());
        }
        None
    }

    /// A TestCase's own rules, checked once every function's body has already
    /// been checked: init/cleanup/initTestCase/cleanupTestCase take nothing, every `rows`
    /// block matches a test_* function field for field with its parameters (any order, all
    /// present, no typo left unnamed), and a test_* function that takes parameters has rows
    /// to fill them -- nothing else ever calls it.
    pub fn check_testcase(&mut self, f: &mut File, c: CompId) {
        for fd in &f.components[c.idx()].funcs {
            let life = matches!(fd.name.as_str(), "init" | "cleanup" | "initTestCase" | "cleanupTestCase");
            if life && !fd.params.is_empty() {
                self.d.error(fd.loc, format!("'{}' takes no parameters in a TestCase", fd.name));
            }
        }

        for ri in 0..f.components[c.idx()].rows.len() {
            let (rloc, rfunc) = (f.components[c.idx()].rows[ri].loc, f.components[c.idx()].rows[ri].func.clone());
            let Some(fi) = find_func(&f.components[c.idx()], &rfunc) else {
                let names: Vec<String> = f.components[c.idx()].funcs.iter().map(|x| x.name.clone()).collect();
                self.d.error(rloc, format!("no function named '{rfunc}'{}", did_you_mean(&rfunc, &names)));
                continue;
            };
            let fd = &f.components[c.idx()].funcs[fi];
            if !fd.name.starts_with("test_") {
                self.d.error(rloc, format!("'{rfunc}' is not a test_* function; rows are for a test's own parameters"));
            }
            let (fname, params) = (fd.name.clone(), fd.params.clone());
            let param_names: Vec<String> = params.iter().map(|p| p.name.clone()).collect();

            for wi in 0..f.components[c.idx()].rows[ri].rows.len() {
                let mut seen: Vec<String> = Vec::new();
                let (rowloc, tag) = (f.components[c.idx()].rows[ri].rows[wi].loc, f.components[c.idx()].rows[ri].rows[wi].tag.clone());
                for fj in 0..f.components[c.idx()].rows[ri].rows[wi].fields.len() {
                    let fl = &f.components[c.idx()].rows[ri].rows[wi].fields[fj];
                    let (floc, fname2) = (fl.loc, fl.name.clone());
                    let Some(p) = params.iter().rev().find(|pp| pp.name == fname2) else {
                        self.d.error(floc, format!("'{fname}' has no parameter '{fname2}'{}", did_you_mean(&fname2, &param_names)));
                        continue;
                    };
                    if seen.contains(&fname2) {
                        self.d.error(floc, format!("row '{tag}' sets '{fname2}' twice"));
                    }
                    seen.push(fname2.clone());

                    let v = fl.value.as_deref();
                    let neg_number = v.is_some_and(|v| v.kind == ExprKind::Unary && v.op == "-" && !v.a.is_empty() && v.a[0].kind == ExprKind::Number);
                    if !v.is_some_and(|v| matches!(v.kind, ExprKind::Number | ExprKind::StringLit | ExprKind::BoolLit) || neg_number) {
                        self.d.error(floc, "a row's field is a literal -- a number (- allowed), a string or true/false -- not a computed expression");
                        continue;
                    }
                    if p.ty.kind == TypeKind::Unknown {
                        continue; // already reported, above this pass
                    }
                    let mut env = Env { comp: Some(c), info: true, ..Env::default() };
                    let mut v = f.components[c.idx()].rows[ri].rows[wi].fields[fj].value.take().expect("checked");
                    let got = self.check(f, &mut v, &mut env, p.ty.clone());
                    self.require_assignable(f, &got, &p.ty, floc, &format!("field '{fname2}'"));
                    f.components[c.idx()].rows[ri].rows[wi].fields[fj].value = Some(v);
                }
                for pn in &param_names {
                    if !seen.contains(pn) {
                        self.d.error(rowloc, format!("row '{tag}' is missing '{pn}'"));
                    }
                }
            }
        }

        // Every test_* function either takes nothing, or is matched by a `rows` block:
        // nothing else can fill its parameters in.
        let comp = &f.components[c.idx()];
        for fd in &comp.funcs {
            if !fd.name.starts_with("test_") || fd.params.is_empty() {
                continue;
            }
            if !comp.rows.iter().any(|r| r.func == fd.name) {
                self.d.error(fd.loc, format!("'{0}' takes parameters, but no 'rows {0} {{ ... }}' gives it any", fd.name));
            }
        }
    }
}
