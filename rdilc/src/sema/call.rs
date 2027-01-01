//! A call (dil_sema.cpp 34119..34744): call() -- a function of this component, one of its
//! callbacks (emitted, and only from a handler or a function), or one of the builtins.

use super::did_you_mean::did_you_mean;
use super::env::Env;
use super::lookup::find_id;
use super::methods::{find_func, param};
use super::read_element::in_binding;
use super::run::Sema;
use crate::ast::*;
use crate::diag::Loc;
use crate::parser::{type_is_number, type_name};

/// A block's range or model calling a component function before the functions have been
/// analysed (see call()).
#[derive(Clone, Debug)]
pub struct DeferredCall {
    pub slot: i32,
    pub fn_: i32,
    pub loc: Loc,
    /// the call itself, whose arguments type an untyped parameter (a copy: dilc keeps a
    /// pointer to the call, which nothing changes before it is read)
    pub call: Option<Expr>,
}

/// What the function checking of one component keeps (dilc's Sema members of these names).
#[derive(Default, Debug)]
pub struct FnCheck {
    pub fns_ready: bool,
    /// The next `if` stmt() checks is a `state = c ? a : b` lowered into one: its condition
    /// is worded as the ternary the user wrote.
    pub next_if_ternary: bool,
    /// Per function of the component being checked: 0 not yet, 1 being checked, 2 done.
    /// See ensure_function().
    pub fn_state: Vec<u8>,
    pub block_slot: i32,
    pub deferred_calls: Vec<DeferredCall>,
    /// material_read() following a write that reads Material itself
    pub material_depth: i32,
    /// ids given to instances whose repeated slot is fed
    pub fed_ids: i32,
}

fn unknown(e: &mut Expr) -> Type {
    e.ty = Type::default();
    e.ty.clone()
}

fn set(e: &mut Expr, t: Type) -> Type {
    e.ty = t;
    e.ty.clone()
}

/// Whether a reason's chain ends in assigning a property.
fn assigns(r: &str) -> bool {
    let tail = match r.rfind(", which ") {
        Some(at) => &r[at + 8..],
        None => r,
    };
    tail.starts_with("assigns '") || tail.starts_with("changes '")
}

const TESTCASE_NAMES: &[(&str, Builtin)] = &[
    ("verify", Builtin::TcVerify),
    ("compare", Builtin::TcCompare),
    ("skip", Builtin::TcSkip),
    ("fail", Builtin::TcFail),
    ("expectFail", Builtin::TcExpectFail),
    ("tryVerify", Builtin::TcTryVerify),
    ("tryCompare", Builtin::TcTryCompare),
    ("wait", Builtin::TcWait),
    ("tap", Builtin::TcTap),
    ("longPress", Builtin::TcLongPress),
    ("doubleTap", Builtin::TcDoubleTap),
    ("swipe", Builtin::TcSwipe),
    ("keyClick", Builtin::TcKeyClick),
    ("type", Builtin::TcType),
    ("back", Builtin::TcBack),
    ("fuzzyCompare", Builtin::TcFuzzyCompare),
    ("ignoreWarning", Builtin::TcIgnoreWarning),
    ("mouseClick", Builtin::TcMouseClick),
    ("mousePress", Builtin::TcMousePress),
    ("mouseRelease", Builtin::TcMouseRelease),
    ("mouseMove", Builtin::TcMouseMove),
    ("mouseDoubleClickSequence", Builtin::TcMouseDoubleClick),
    ("mouseDoubleClick", Builtin::TcMouseDoubleClick),
    ("mouseDrag", Builtin::TcMouseDrag),
    ("mouseWheel", Builtin::TcMouseWheel),
    ("keyPress", Builtin::TcKeyPress),
    ("keyRelease", Builtin::TcKeyRelease),
    ("keySequence", Builtin::TcKeySequence),
    ("touchEvent", Builtin::TcTouchEvent),
];

const CANVAS_METHODS: &[&str] = &[
    "requestPaint",
    "markDirty",
    "loadImage",
    "unloadImage",
    "isImageLoaded",
    "isImageLoading",
    "isImageError",
    "requestAnimationFrame",
    "cancelRequestAnimationFrame",
    "toDataURL",
];

impl Sema<'_> {
    fn find_id_call(&self, f: &File, env: &Env, n: &str) -> Option<ElemId> {
        if !env.info {
            return None;
        }
        find_id(f, self.current_info.as_ref()?, n, env.elem)
    }

    fn comp_has_func(f: &File, env: &Env, n: &str) -> bool {
        env.comp.is_some_and(|c| find_func(&f.components[c.idx()], n).is_some())
    }

    /// `el` given an id of dilc's own when it has none (`dilScope<n>`), and the call made a
    /// method on it.
    fn call_on_scope(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, el: ElemId) -> Type {
        if f.elem(el).id.is_empty() {
            self.scope_ids += 1;
            let x = f.elem_mut(el);
            x.id = format!("dilScope{}", self.scope_ids);
            super::lower::bump_id_generation();
            x.made_id = true;
        }
        let mut obj = Expr::new(ExprKind::Ident, e.loc);
        obj.text = f.elem(el).id.clone();
        e.object = Some(Box::new(obj));
        e.qual = f.elem(el).id.clone();
        self.method(f, e, env)
    }

    pub fn call(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        // A TestCase's SignalSpy methods and touchEvent chains.
        if let Some(c) = env.comp
            && f.components[c.idx()].base == "TestCase"
            && let Some(t) = self.testcase_special(f, e, env)
        {
            return t;
        }

        // `Drag.drop()` with nothing in front of it: the element the handler is on, or the
        // nearest one above it that carries a Drag.
        if e.qual == "Drag" && e.object.is_none() {
            let mut on = env.elem;
            while let Some(x) = on
                && !f.elem(x).has_drag
                && f.elem(x).parent.is_some()
            {
                on = f.elem(x).parent;
            }
            let Some(on) = on else {
                self.d.error(e.loc, format!("'Drag.{0}' needs an element that is being dragged; write it as <id>.Drag.{0}()", e.text));
                return unknown(e);
            };
            return self.drag_method(f, e, on, env);
        }

        // The attached `ToolTip.show(text, timeout)` and `ToolTip.hide()`, from a
        // handler: the window's shared tip, said about the element the handler is on (or
        // the component's root, from a function), now -- for `timeout` ms, or until hidden
        // when it is left out (-1).
        if e.qual == "ToolTip"
            && (e.text == "show" || e.text == "hide")
            && e.object.as_deref().is_none_or(|o| o.kind == ExprKind::Ident && o.text == "ToolTip")
            && !self.is_local_or_param(env, "ToolTip")
            && self.find_id_call(f, env, "ToolTip").is_none()
        {
            let on = env.elem.or_else(|| env.comp.and_then(|c| f.components[c.idx()].root));
            let mut params = Vec::new();
            if e.text == "show" {
                params.push(param("text", Type::of(TypeKind::String)));
                let mut ms = param("timeout", Type::of(TypeKind::Real));
                let mut d = Expr::new(ExprKind::Unary, e.loc);
                d.op = "-".into();
                let mut one = Expr::new(ExprKind::Number, e.loc);
                one.num = 1.0;
                one.is_int = true;
                d.a.push(one);
                ms.def = Some(std::rc::Rc::new(d));
                params.push(ms);
            }
            self.check_args(f, e, env, Some(&params));
            let Some(on) = on else {
                self.d.error(e.loc, format!("'ToolTip.{}()' needs an element to show the tip about", e.text));
                return unknown(e);
            };
            if in_binding(env) {
                self.d.error(e.loc, format!("a binding cannot call 'ToolTip.{}()'; call it from a handler", e.text));
            } else if env.fn_ >= 0 {
                let w = format!("calls 'ToolTip.{}()'", e.text);
                self.wrote(env, &w);
            }
            // It keeps a dil::TipAttached beside it, as one writing ToolTip.* does: what
            // tells the shared tip the element went away.
            f.elem_mut(on).has_tip = true;
            e.object = None;
            e.callee = Callee::ElementMethod;
            e.ref_elem = Some(on);
            e.ref_what = if e.text == "show" { b'Q' } else { b'q' };
            return set(e, Type::of(TypeKind::Void));
        }

        // What sema itself wrote for a `textRole` / `valueRole` (roles_pre_pass()).
        if e.qual == "$roles" {
            return self.roles_project(f, e, env);
        }

        // `Dil.locale().timeFormat(Locale.ShortFormat)`: DIL has the one locale, the app's
        // language plus the system's 12/24-hour setting, so the locale is not a value and
        // this is a builtin of its own.
        if let Some(o) = e.object.as_deref()
            && o.kind == ExprKind::Call
            && o.qual == "Dil"
            && o.text == "locale"
            && o.a.is_empty()
            && e.text == "timeFormat"
            && !self.is_local_or_param(env, "Dil")
        {
            e.object = None;
            e.qual = "Dil".into();
            return self.builtin_call(f, e, env, Builtin::LocaleTimeFormat, "Dil.locale().timeFormat");
        }

        // Math.floor(x), Dil.rgba(...), Clipboard.setText(s), dTr("..."): the compiled
        // builtins. `Platform` is guarded the same way Material/Date/Calendar are: an app
        // that declares its own `global Platform` shadows this one. `Toast` likewise, and
        // an app's own component or global of that name -- an app's own Toast -- wins
        // over it too.
        let q = e.qual.clone();
        let guarded = matches!(q.as_str(), "Material" | "Date" | "Calendar" | "Platform" | "String" | "StandardPaths")
            || (matches!(q.as_str(), "Toast" | "SystemToast" | "Notification" | "Work") && !self.builtin_shadowed(&q));
        if (matches!(q.as_str(), "Math" | "Dil" | "Clipboard") || (guarded && self.find_id_call(f, env, &q).is_none())) && !self.is_local_or_param(env, &q) {
            let id = self.namespaced_builtin(&q, &e.text);
            let what = format!("{q}.{}", e.text);
            // A component from a URL or from source text at run time stays out
            // what is created is a
            // component dilc compiled.
            if id == Builtin::None && q == "Dil" && (e.text == "createComponent") {
                self.d.error(
                    e.loc,
                    format!(
                        "'{what}' makes a component while running, which DIL does not: create one it compiled, by its name or an inline Component's id -- Card.createObject(board, {{ ... }}), note.createObject(board), or stack.push(SettingsPage, {{ ... }})"
                    ),
                );
                self.check_args(f, e, env, None);
                return unknown(e);
            }
            // Dil.color("red"): the colour a string names, as a value given where a colour
            // is wanted is -- the argument itself, converted.
            if id == Builtin::None && q == "Dil" && e.text == "color" && e.a.len() == 1 {
                let mut sub = env.clone();
                sub.length = false;
                let color = Type::of(TypeKind::Color);
                let got = self.check_assign(f, &mut e.a[0], &mut sub, &color);
                let at = e.a[0].loc;
                self.require_assignable(f, &got, &color, at, "the argument of 'Dil.color'");
                let inner = e.a.remove(0);
                *e = inner;
                return set(e, color);
            }
            // What there is that does not map onto DIL, each said by name rather than
            // with a guess at a spelling.
            if id == Builtin::None && q == "Dil" {
                const NO: &[(&str, &str)] = &[
                    ("md5", "DIL has no hash builtin; compute it in a native function"),
                    ("resolvedUrl", "a DIL app has no source files to resolve a URL against; write the path or URL itself"),
                    ("quit", "an app is left by the system (the back gesture, the task switcher); DIL has no Dil.quit()"),
                    ("binding", "a DIL binding is written where the property is, `width: other.width * 2`; a handler that assigns ends it"),
                    ("include", "DIL has no script files; import a .dil and call its functions"),
                    ("exit", "an app is left by the system; DIL has no Dil.exit()"),
                ];
                if let Some(&(_, why)) = NO.iter().find(|n| n.0 == e.text) {
                    self.d.error(e.loc, format!("'{what}': {why}"));
                    self.check_args(f, e, env, None);
                    return unknown(e);
                }
            }
            if id == Builtin::None {
                let m = format!("unknown builtin '{what}'{}", did_you_mean(&e.text, &self.builtin_candidates(&q)));
                self.d.error(e.loc, m);
                self.check_args(f, e, env, None);
                return unknown(e);
            }
            return self.builtin_call(f, e, env, id, &what);
        }
        // getContext("2d") (F2): free, as Canvas.onPaint calls it,
        // legal anywhere a plain function is.
        if e.object.is_none() {
            for (n, id) in [("getContext", Builtin::CanvasGetContext), ("dTr", Builtin::DTr), ("dTranslate", Builtin::DTranslate)] {
                if e.text == n && !self.is_local_or_param(env, n) && !Sema::comp_has_func(f, env, n) {
                    return self.builtin_call(f, e, env, id, n);
                }
            }
        }

        // TestCase built-ins: verify, compare, tap, ... -- free functions
        // that only exist inside a function of a component whose base is TestCase.
        if e.object.is_none()
            && e.qual.is_empty()
            && let Some(c) = env.comp
            && f.components[c.idx()].base == "TestCase"
            && !self.is_local_or_param(env, &e.text)
            && find_func(&f.components[c.idx()], &e.text).is_none()
            && let Some(&(_, id)) = TESTCASE_NAMES.iter().find(|n| n.0 == e.text)
        {
            let what = e.text.clone();
            return self.builtin_call(f, e, env, id, &what);
        }

        let free = |s: &Sema, e: &Expr, env: &Env, n: &str| e.object.is_none() && e.qual.is_empty() && e.text == n && !s.is_local_or_param(env, n) && !Sema::comp_has_func(f, env, n);

        // JavaScript's String(x): x as interpolation writes it.
        if free(self, e, env, "String") && e.a.len() == 1 {
            let v = e.a.remove(0);
            let mut w = Expr::new(ExprKind::Interp, e.loc);
            w.parts.push(InterpPart { is_expr: true, expr: Some(Box::new(v)), ..InterpPart::default() });
            *e = w;
            return self.check(f, e, env, Type::of(TypeKind::String));
        }

        // console.log(a, b): the values written out, spaces between, one line.
        if let Some(o) = e.object.as_deref()
            && o.kind == ExprKind::Ident
            && o.text == "console"
            && matches!(e.text.as_str(), "log" | "warn" | "error" | "info" | "debug")
            && !self.is_local_or_param(env, "console")
        {
            let mut line = Expr::new(ExprKind::Interp, e.loc);
            for (i, a) in std::mem::take(&mut e.a).into_iter().enumerate() {
                if i > 0 {
                    line.parts.push(InterpPart { literal: " ".into(), ..InterpPart::default() });
                }
                line.parts.push(InterpPart { is_expr: true, expr: Some(Box::new(a)), ..InterpPart::default() });
            }
            e.a.push(line);
            e.object = None;
            e.qual = "console".into();
            let what = format!("console.{}", e.text);
            return self.builtin_call(f, e, env, Builtin::ConsoleLog, &what);
        }

        // Number.fromLocaleString(locale, text): the text read as `locale` writes numbers
        // (Dil.locale(name), its name to DIL): its group separators skipped, its decimal
        // point, digits and signs; NaN for text that is no number.
        if let Some(o) = e.object.as_deref()
            && o.kind == ExprKind::Ident
            && o.text == "Number"
            && e.text == "fromLocaleString"
            && e.a.len() == 2
            && !self.is_local_or_param(env, "Number")
        {
            e.object = None;
            e.qual = "Number".into();
            self.typed_args(f, e, env, "Number.fromLocaleString", 2, &[Type::of(TypeKind::String), Type::of(TypeKind::String)]);
            e.callee = Callee::Builtin;
            e.builtin = Builtin::LocaleFromString;
            return set(e, Type::of(TypeKind::Real));
        }

        // JavaScript's Number(x): a number as it is, a string's toFloat().
        if free(self, e, env, "Number") && e.a.len() == 1 {
            let mut sub = env.clone();
            sub.length = false;
            let t = self.check(f, &mut e.a[0], &mut sub, Type::default());
            if type_is_number(&t) {
                let v = e.a.remove(0);
                *e = v;
                return set(e, t);
            }
            // A string read as JavaScript's Number() reads it: blank is 0, "0x1f" is 31,
            // "Infinity" is, and text that is no number is NaN -- toFloat() made all of
            // those 0 (dilc review 2026-10-28b).
            if t.kind == TypeKind::String {
                let v = e.a.remove(0);
                let mut w = Expr::new(ExprKind::Unary, v.loc);
                w.op = "jsnum".into();
                w.ty = Type::of(TypeKind::Real);
                w.a.push(v);
                *e = w;
                return set(e, Type::of(TypeKind::Real));
            }
            // Anything else has no number to be: said of Number(), not of the toFloat() it
            // used to be turned into ("a bool has no method 'toFloat'": dilc review 2027-01-01).
            if t.kind != TypeKind::Unknown {
                let tail = if t.kind == TypeKind::Bool { "; write the two numbers, as in b ? 1 : 0" } else { "" };
                self.d.error(e.loc, format!("Number() takes a number or a string, not {}{tail}", type_name(&t)));
            }
            return set(e, Type::default());
        }

        // JavaScript's parseInt(s, radix) and parseFloat(s): the number a string starts
        // with, as JavaScript reads it -- "12px" is 12, "ff" in radix 16 is 255 (DIL review
        // 2026-10-24).
        if e.object.is_none()
            && e.qual.is_empty()
            && (e.text == "parseInt" || e.text == "parseFloat")
            && !e.a.is_empty()
            && !self.is_local_or_param(env, &e.text)
            && !Sema::comp_has_func(f, env, &e.text)
        {
            // Given a number, JavaScript reads the text it prints as: the number itself,
            // whole for parseInt.
            let mut sub = env.clone();
            sub.length = false;
            let t = self.check(f, &mut e.a[0], &mut sub, Type::default());
            let whole = e.text == "parseInt";
            if type_is_number(&t) {
                let v = e.a.remove(0);
                if !whole || t.kind == TypeKind::Int {
                    *e = v;
                    return set(e, t);
                }
                let mut w = Expr::new(ExprKind::Unary, v.loc);
                w.op = "int".into();
                w.ty = Type::of(TypeKind::Int);
                w.a.push(v);
                *e = w;
                return set(e, Type::of(TypeKind::Int));
            }
            e.object = Some(Box::new(e.a.remove(0)));
            if t.kind == TypeKind::String {
                let what = e.text.clone();
                return self.builtin_call(f, e, env, if whole { Builtin::ParseInt } else { Builtin::ParseFloat }, &what);
            }
            e.a.clear();
            e.text = if whole { "toInt" } else { "toFloat" }.into();
            return self.method(f, e, env);
        }

        // JavaScript's free functions for URLs, and RegExp(pattern, flags).
        for (n, id) in [("encodeURIComponent", Builtin::EncodeUriComponent), ("decodeURIComponent", Builtin::DecodeUriComponent), ("RegExp", Builtin::RegExp)] {
            if free(self, e, env, n) {
                return self.builtin_call(f, e, env, id, n);
            }
        }

        // `forceActiveFocus()` alone: the element the handler is written on.
        if e.object.is_none()
            && e.qual.is_empty()
            && e.text == "forceActiveFocus"
            && let Some(el) = env.elem
            && !Sema::comp_has_func(f, env, "forceActiveFocus")
        {
            return self.focus_method(f, e, el, env);
        }

        // A function declared on an element: `flick.zoomTo(...)`, or plain `zoomTo(...)` in
        // that element's own code -- the component function it was lowered to.
        if env.comp.is_some() && env.info {
            let owner = if e.object.as_deref().is_some_and(|o| o.kind == ExprKind::Ident) && !self.is_local_or_param(env, &e.qual) {
                self.find_id_call(f, env, &e.qual)
            } else if e.object.is_none() && e.qual.is_empty() && !self.is_local_or_param(env, &e.text) {
                env.elem
            } else {
                None
            };
            if let Some(owner) = owner
                && let Some(lf) = f.elem(owner).local_funcs.get(&e.text).cloned()
            {
                e.object = None;
                e.qual.clear();
                e.text = lf;
            }
        }

        // Called on anything but this component's own name, it is a method. env.comp is None
        // inside a global's own binding (a derived property's initializer, which a global
        // function call can now reach) -- there is no component name to match there.
        let component_qualified =
            e.object.as_deref().is_some_and(|o| o.kind == ExprKind::Ident) && !self.is_local_or_param(env, &e.qual) && env.comp.is_some() && Sema::is_component_name(f, env, &e.qual);
        // `root.forceActiveFocus()`, with root naming this component: the root element's,
        // unless the component has a function by that name.
        if component_qualified
            && e.text == "forceActiveFocus"
            && let Some(root) = env.comp.and_then(|c| f.components[c.idx()].root)
            && !Sema::comp_has_func(f, env, "forceActiveFocus")
        {
            return self.focus_method(f, e, root, env);
        }
        // `Card.create(board, { ... })`, and `note.create(board)` for an inline Component --
        // or the spelling, createObject.
        if e.object.as_deref().is_some_and(|o| o.kind == ExprKind::Ident) && (e.text == "create" || e.text == "createObject") && !self.is_local_or_param(env, &e.qual) {
            let named = self.find_id_call(f, env, &e.qual);
            if let Some(n) = named
                && f.elem(n).kind == "Component"
            {
                if let Some(blk) = self.creatable_named(f, &e.qual, env.elem, true) {
                    return self.create_call(f, e, env, None, Some(blk));
                }
            } else if named.is_none()
                && !(component_qualified && Sema::comp_has_func(f, env, "create"))
                && let Some(made) = self.handle_component(f, &e.qual)
            {
                return self.create_call(f, e, env, Some(made), None);
            }
        }
        // `monthGrid.locale.standaloneMonthName(m)`: DIL has the language the app is in and
        // no other, so the locale is not a value and its names are Date.monthName and
        // Date.dayName.
        if let Some(o) = e.object.as_deref()
            && o.kind == ExprKind::Member
            && o.text == "locale"
            && o.a.len() == 1
            && o.a[0].kind == ExprKind::Ident
            && !self.is_local_or_param(env, &o.a[0].text)
            && env.info
            && self.find_id_call(f, env, &o.a[0].text).is_some()
            && matches!(e.text.as_str(), "standaloneMonthName" | "monthName" | "standaloneDayName" | "dayName")
        {
            let month = e.text.contains("onth");
            e.object = None;
            e.qual = "Date".into();
            e.text = if month { "monthName" } else { "dayName" }.into();
            let what = format!("locale.{}", if month { "monthName" } else { "dayName" });
            return self.builtin_call(f, e, env, if month { Builtin::DateMonthName } else { Builtin::DateDayName }, &what);
        }
        if e.object.is_some() && !component_qualified {
            return self.method(f, e, env);
        }

        // Inside a global's own binding there is no component to look in: a bare name is
        // the global's own function, the same call as `Theme.shade(x)`, or nothing.
        let Some(ci) = env.comp else {
            if let Some(g) = env.global_self
                && e.qual.is_empty()
                && f.globals[g.idx()].funcs.iter().any(|gf| gf.name == e.text)
            {
                return self.global_method(f, e, g, env);
            }
            self.d.error(e.loc, format!("'{}' is not a function in scope here", e.text));
            for a in &mut e.a {
                self.check(f, a, env, Type::default());
            }
            return unknown(e);
        };

        if let Some(i) = f.components[ci.idx()].funcs.iter().position(|x| x.name == e.text) {
            return self.call_function(f, e, env, ci, i);
        }

        if let Some(k) = f.components[ci.idx()].callbacks.iter().position(|k| k.name == e.text) {
            e.callee = Callee::Callback;
            let (ps, kname) = (f.components[ci.idx()].callbacks[k].params.clone(), f.components[ci.idx()].callbacks[k].name.clone());
            self.check_args(f, e, env, Some(&ps));
            if env.fn_ >= 0 {
                self.wrote(env, &format!("emits '{kname}'"));
            } else if env.slot.is_some() {
                self.d.error(e.loc, format!("a binding cannot emit '{kname}'; emit it from a handler"));
            }
            return set(e, Type::of(TypeKind::Void));
        }

        // A function written in a delegate, called from inside it: its body, inlined here.
        // Its body is checked on the element it is written on, as scoping goes for a function
        // where it is declared; its arguments where the call is.
        if e.object.is_none() {
            let mut el = env.elem;
            while let Some(x) = el {
                if let Some(fi) = f.elem(x).repeat_funcs.iter().position(|r| r.name == e.text) {
                    let fr = MemberRef { owner: Owner::Elem(x), list: 2, index: fi as u32 };
                    return self.inline_call(f, e, env, fr, Some(x));
                }
                el = f.elem(x).parent;
            }
        }

        // Scoping: inside an element, its own methods are in scope -- `close()` in a
        // function written in a Window. The innermost instance around the call whose
        // component has it, called as `<id>.close()`.
        if e.object.is_none() {
            let mut el = env.elem;
            while let Some(x) = el {
                let xe = f.elem(x);
                if let Some(ic) = xe.instance_of
                    && xe.owning_repeat.is_none()
                    && find_func(&f.components[ic.idx()], &e.text).is_some()
                {
                    return self.call_on_scope(f, e, env, x);
                }
                el = xe.parent;
            }
        }

        // The same for a Canvas's own methods: `requestPaint()` or `loadImage(url)` written
        // inside a Canvas, which is allowed, is the innermost Canvas's.
        if CANVAS_METHODS.contains(&e.text.as_str()) && e.object.is_none() {
            let mut el = env.elem;
            while let Some(x) = el {
                let xe = f.elem(x);
                if xe.instance_of.is_none() && xe.kind == "Canvas" && xe.owning_repeat.is_none() {
                    return self.call_on_scope(f, e, env, x);
                }
                el = xe.parent;
            }
        }

        let m = format!("no function or callback named '{}'{}", e.text, did_you_mean(&e.text, &Sema::callable_candidates(f, env)));
        self.d.error(e.loc, m);
        self.check_args(f, e, env, None);
        unknown(e)
    }

    /// call()'s loop over the component's functions: the call of function `i`.
    fn call_function(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, ci: CompId, i: usize) -> Type {
        let fr = super::members::comp_func(ci, i);
        e.callee = Callee::Function;
        e.func = Some(fr);

        // Parameters written without types take them from this call, when it is the first;
        // the function is then checked, here and now, since nothing before this could have.
        let pending = self.params_pending(f, fr);
        if pending {
            for k in 0..e.a.len() {
                let mut sub = env.clone();
                sub.length = false;
                let want = f.components[ci.idx()].funcs[i].params.get(k).map(|p| p.ty.clone()).unwrap_or_default();
                let _ = self.check_assign(f, &mut e.a[k], &mut sub, &want);
            }
            self.infer_params(f, fr, e);
        } else {
            let ps = f.components[ci.idx()].funcs[i].params.clone();
            self.check_args(f, e, env, Some(&ps));
        }

        // Not checked yet, and nothing left to infer: checked now, so that a return type
        // left to its body is known here. First reached from a handler or a binding, after
        // close_functions() ran, it is closed on its own as well.
        if i < self.fncheck.fn_state.len() && self.fncheck.fn_state[i] == 0 && !self.params_pending(f, fr) {
            self.ensure_function(f, ci, i as i32);
            if self.fncheck.fns_ready {
                self.close_lazy(f, ci, i as i32);
            }
        }

        let fname = f.components[ci.idx()].funcs[i].name.clone();
        // A function override's body calling a function that writes (S3-4). A call that
        // assigns wins over a direct reason or an emit: onDestruction refuses only that one.
        if let Some(wo) = env.writes_out
            && self.fncheck.fns_ready
            && i < self.fns.len()
            && !self.fns[i].all_writes.is_empty()
        {
            // The assignment when it makes one, whatever it did first.
            let fi = &self.fns[i];
            let mine = format!("calls '{fname}', which {}", if fi.all_assigns.is_empty() { &fi.all_writes } else { &fi.all_assigns });
            let w = &mut self.scratch.strings[wo];
            if w.is_empty() || (assigns(&mine) && !(assigns(w) && w.contains(", which "))) {
                *w = mine;
            }
        }
        if env.fn_ >= 0 {
            // Closed over in close_functions().
            self.fns[env.fn_ as usize].calls.push(i as i32);
        } else if env.slot.is_some() && (!self.fncheck.fns_ready || i >= self.fns.len()) {
            // A block's range or model is checked before the component's functions are
            // (its count slot is something they may read), so what the function reads is
            // not known yet: remembered, and merged into the block's count slot once it is.
            if self.fncheck.block_slot >= 0 {
                let d = DeferredCall { slot: self.fncheck.block_slot, fn_: i as i32, loc: e.loc, call: Some(super::blocks::clone_expr(e)) };
                self.fncheck.deferred_calls.push(d);
            } else {
                self.d.error(e.loc, format!("'{fname}' cannot be called here: the component's functions are not known yet at this point"));
            }
        } else if let Some(at) = env.slot {
            // A binding depends on everything the function reads.
            let fd = &f.components[ci.idx()].funcs[i];
            let fi = &self.fns[i];
            if fd.is_native && !fd.has_reads {
                self.d.error(
                    e.loc,
                    format!("'{fname}' is native C++ with no reads(...), so a binding cannot call it; list what it reads, as in reads(title), or call it from a handler"),
                );
            } else if !fi.all_writes.is_empty() {
                let m = format!("'{fname}' {}, so a binding cannot call it; call it from a handler", fi.all_writes);
                self.d.error(e.loc, m);
            }
            let all = self.fns[i].all.clone();
            let s = self.slot_mut(at);
            super::functions::merge(s, &all);
            self.mark_binding_calls(f, ci, i as i32);
        }
        let ret = f.components[ci.idx()].funcs[i].ret.clone();
        set(e, ret)
    }
}
