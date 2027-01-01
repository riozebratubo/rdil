//! Expression checking (dil_sema.cpp 29255..29913): check_assign, check, converted,
//! check_as_is, struct_lit, list_lit, wrap_captures, index_expr; with the Env helpers of
//! 7270.. (is_local_or_param, is_global_sibling, is_component_name) and the truthiness of
//! 26876 (truthy_type, as_condition).
//!
//! The expression being checked is the caller's, taken out of the File (D14): `f` is the
//! rest of it, readable and writable meanwhile.

use super::declare::{find_field, struct_type};
use super::elements::text_enum_as_string;
use super::element_tables::font_scale_prop;
use super::env::{Env, SlotAt};
use super::info::Slot;
use super::run::Sema;
use super::tail::{parse_color, parse_color_name};
use super::types::{builtin_named, is_regex_match};
use crate::ast::*;
use crate::parser::{type_is_number, type_name};
use std::collections::BTreeSet;

/// `e` becomes `kind op` over what it was, of type `ty` (dilc's
/// `auto inner = make_unique<Expr>(move(e)); Expr w; ...; e = move(w)`).
pub fn wrap(e: &mut Expr, kind: ExprKind, op: &str, ty: Type) {
    let inner = std::mem::take(e);
    let mut w = Expr::new(kind, inner.loc);
    w.op = op.into();
    w.ty = ty;
    w.a.push(inner);
    *e = w;
}

/// JavaScript's truthiness. `e` becomes a Unary
/// "?" over what it was, which the emitter writes as the test its operand's type calls for.
pub fn truthy_type(f: &File, t: &Type) -> bool {
    match t.kind {
        TypeKind::Int | TypeKind::Real | TypeKind::String | TypeKind::Element | TypeKind::Handle | TypeKind::Native => true,
        // `if (m)` after re.exec(s): JavaScript's match array, or null.
        TypeKind::Struct => is_regex_match(f, t),
        _ => false,
    }
}

/// Whether `e`, of type `t`, can stand as a condition -- turning it into its truth when it
/// is not already a bool.
pub fn as_condition(f: &File, e: &mut Expr, t: &Type) -> bool {
    if t.kind == TypeKind::Bool || t.kind == TypeKind::Unknown {
        return true;
    }
    if !truthy_type(f, t) {
        return false;
    }
    wrap(e, ExprKind::Unary, "?", Type::of(TypeKind::Bool));
    true
}

/// Whether a string literal reads as a number the way the runtime's dil::str_to_float reads
/// one (dil_builtins.cpp's parse_float): spaces around it, a sign, digits with one decimal
/// separator, an exponent, nothing else. The separator is the active locale's while
/// running, so both '.' and ',' pass here.
pub fn literal_reads_as_number(s: &str) -> bool {
    let s = s.as_bytes();
    let space = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r');
    'outer: for decimal in *b".," {
        let (mut a, mut b) = (0, s.len());
        while a < b && space(s[a]) {
            a += 1;
        }
        while b > a && space(s[b - 1]) {
            b -= 1;
        }
        let mut i = a;
        if i < b && (s[i] == b'+' || s[i] == b'-') {
            i += 1;
        }
        let (mut digits, mut point) = (0, false);
        while i < b {
            if s[i].is_ascii_digit() {
                digits += 1;
            } else if s[i] == decimal && !point {
                point = true;
            } else {
                break;
            }
            i += 1;
        }
        if digits == 0 {
            continue;
        }
        if i < b && (s[i] == b'e' || s[i] == b'E') {
            i += 1;
            if i < b && (s[i] == b'+' || s[i] == b'-') {
                i += 1;
            }
            let mut exp_digits = 0;
            while i < b && s[i].is_ascii_digit() {
                exp_digits += 1;
                i += 1;
            }
            if exp_digits == 0 {
                continue 'outer;
            }
        }
        if i == b {
            return true;
        }
    }
    false
}

/// Whether a component's root is a Window, written so or inherited.
pub fn window_component(f: &File, c: CompId) -> bool {
    let c = &f.components[c.idx()];
    if c.name == "Window" || c.base == "Window" || c.root.is_some_and(|r| f.elem(r).kind == "Window") {
        return true;
    }
    c.ancestors.iter().any(|a| a == "Window")
}

impl Sema<'_> {
    /// The slot an Env records into.
    pub fn slot_mut(&mut self, at: SlotAt) -> &mut Slot {
        match at {
            SlotAt::Info(i) => &mut self.current_info.as_mut().expect("an Info slot without an Info").slots[i],
            SlotAt::Sink(i) => &mut self.scratch.sinks[i],
            SlotAt::Fn(i) => &mut self.fns[i].reads,
        }
    }

    pub fn slot_ref(&self, at: SlotAt) -> &Slot {
        match at {
            SlotAt::Info(i) => &self.current_info.as_ref().expect("an Info slot without an Info").slots[i],
            SlotAt::Sink(i) => &self.scratch.sinks[i],
            SlotAt::Fn(i) => &self.fns[i].reads,
        }
    }

    pub fn is_local_or_param(&self, env: &Env, n: &str) -> bool {
        if let Some(s) = env.scope
            && self.scratch.scopes[s].iter().any(|l| l.0 == n)
        {
            return true;
        }
        env.params.as_ref().is_some_and(|ps| ps.iter().any(|p| p.name == n))
    }

    /// A sibling property read by its bare name in a global's own binding, as `accent.a`
    /// inside global Theme: a value, like a local, not an id.
    pub fn is_global_sibling(f: &File, env: &Env, n: &str) -> bool {
        match (env.global_self, env.global_reads) {
            (Some(g), Some(_)) => f.globals[g.idx()].props.iter().any(|p| p.name == n),
            _ => false,
        }
    }

    pub fn is_component_name(f: &File, env: &Env, n: &str) -> bool {
        let c = &f.components[env.comp.expect("a component").idx()];
        n == c.name || c.root.is_some_and(|r| f.elem(r).has_id(n))
    }

    /// A value given to something, converted.
    /// -
    pub fn check_assign(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, want: &Type) -> Type {
        let saved = env.coerce;
        env.coerce = true;
        let t = self.check(f, e, env, want.clone());
        env.coerce = saved;
        t
    }

    pub fn check(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, mut want: Type) -> Type {
        // Where a Canvas style is wanted a literal is a colour, as it is anywhere a colour
        // is. rgb(), rgba(), hsl() and hsla() are Context2D's own, read when
        // drawing.
        if builtin_named(&want, "canvasstyle") {
            let css = e.kind == ExprKind::StringLit && (e.text.starts_with("rgb") || e.text.starts_with("hsl"));
            want = Type::of(if css { TypeKind::String } else { TypeKind::Color });
        }
        // An arrow given as a value: what it would close over is refused.
        if e.kind == ExprKind::Ident && e.text.starts_with("dil_arrow") {
            self.arrow_captures(f, e, env);
        }
        let coerce = env.coerce;
        env.coerce = false; // what is inside the value is not the value
        let got = self.check_as_is(f, e, env, want.clone());
        env.coerce = coerce;
        if !coerce || got.kind == TypeKind::Unknown {
            return got;
        }
        self.converted(f, e, &got, &want)
    }

    /// A value of type `got`, checked, made into what `want` takes the way conversion goes
    /// given to something -- or left as it is, for the caller to refuse. Apart from check(),
    /// for the places that have to see what a value is before deciding what it should
    /// become: the returns of a function whose type they decide, the elements of a list
    /// whose type they decide.
    pub fn converted(&mut self, f: &File, e: &mut Expr, got: &Type, want: &Type) -> Type {
        if want.kind == TypeKind::String && (got.kind == TypeKind::Int || got.kind == TypeKind::Real) {
            let inner = std::mem::take(e);
            let mut w = Expr::new(ExprKind::Interp, inner.loc);
            w.ty = Type::of(TypeKind::String);
            w.parts.push(InterpPart { is_expr: true, expr: Some(Box::new(inner)), ..InterpPart::default() });
            *e = w;
            return Type::of(TypeKind::String);
        }
        // A number or a string given where a bool is wanted: its truth.
        if want.kind == TypeKind::Bool
            && got.kind != TypeKind::Bool
            && truthy_type(f, got)
            && got.kind != TypeKind::Element
            && got.kind != TypeKind::Handle
            && got.kind != TypeKind::Native
        {
            as_condition(f, e, got);
            return Type::of(TypeKind::Bool);
        }
        // A string given where a colour is wanted: the colour it names.
        if want.kind == TypeKind::Color && got.kind == TypeKind::String {
            wrap(e, ExprKind::Unary, "strcolor", Type::of(TypeKind::Color));
            return Type::of(TypeKind::Color);
        }
        // A string given where a number is wanted: the number it reads as
        // it (`contentScaleX: App.setting("width")`). A literal that can never read as one
        // is refused, rather than quietly becoming 0 on the device (dilc review pass 2,
        // 2026-10-18).
        if (want.kind == TypeKind::Int || want.kind == TypeKind::Real) && got.kind == TypeKind::String {
            if e.kind == ExprKind::StringLit && e.op.is_empty() && !literal_reads_as_number(&e.text) {
                let what = if want.kind == TypeKind::Int { "an int" } else { "a real" };
                self.d.error(e.loc, format!("'{}' is not a number; {what} takes one", e.text));
                return want.clone();
            }
            wrap(e, ExprKind::Unary, "strnum", Type::of(TypeKind::Real));
            if want.kind == TypeKind::Real {
                return Type::of(TypeKind::Real);
            }
            wrap(e, ExprKind::Unary, "int", Type::of(TypeKind::Int));
            return Type::of(TypeKind::Int);
        }
        if want.kind == TypeKind::Int && got.kind == TypeKind::Real {
            wrap(e, ExprKind::Unary, "int", Type::of(TypeKind::Int));
            return Type::of(TypeKind::Int);
        }
        // A handle to a component built on Window given where a Window is wanted: the
        // window it is (`DocWindow.create(...)` handed to `Windows.raise(w)` or a
        // `property Window`).
        if want.kind == TypeKind::Element && want.name == "Window" && got.kind == TypeKind::Handle && got.comp.is_some_and(|c| window_component(f, c)) {
            wrap(e, ExprKind::Unary, "handleitem", want.clone());
            return want.clone();
        }
        got.clone()
    }

    pub fn check_as_is(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, want: Type) -> Type {
        // A TestCase's SignalSpy reads and touchEvent(...) chains.
        if let Some(c) = env.comp
            && f.components[c.idx()].base == "TestCase"
            && let Some(t) = self.testcase_special(f, e, env)
        {
            return t;
        }
        let set = |e: &mut Expr, t: Type| {
            e.ty = t.clone();
            t
        };
        match e.kind {
            ExprKind::Number => {
                if e.unit == Unit::Ms || e.unit == Unit::Sec {
                    // An animation element's duration is milliseconds, written bare
                    // writes it or with a unit: the unit is gone by here.
                    if env.duration {
                        if e.unit == Unit::Sec {
                            e.num *= 1000.0;
                        }
                        e.unit = Unit::None;
                        e.is_int = false;
                        return set(e, Type::of(TypeKind::Real));
                    }
                    self.d.error(e.loc, "a duration like 200ms only means something as an animation's duration");
                    return set(e, Type::default());
                }
                // 16sp is 16dp times the system font-size setting: a real, written out as
                // that product wherever it appears -- a length, or a plain `real` a length
                // is later made from, such as a theme's `property real fontSize: 14sp`. The
                // binding that wrote it depends on the setting the way one reading
                // Screen.fontScale by hand would. A duration or a whole number is no place
                // for it.
                if e.unit == Unit::Sp {
                    if env.duration || want.kind == TypeKind::Int {
                        let not = if env.duration { "a duration" } else { "a whole number" };
                        self.d.error(e.loc, format!("16sp is a size that follows the system font scale; it is not {not}"));
                        return set(e, Type::default());
                    }
                    e.is_int = false;
                    let fs = font_scale_prop();
                    if env.comp.is_none()
                        && let Some(pr) = env.platform_reads
                        && fs >= 0
                    {
                        note_platform_read(&mut self.scratch.int_lists[pr], fs);
                    } else if let Some(at) = env.slot
                        && env.info
                        && fs >= 0
                    {
                        let s = self.platform_slot(fs);
                        self.slot_mut(at).deps.push(s);
                    }
                    return set(e, Type::of(TypeKind::Real));
                }
                // A whole number an int cannot hold is a real, as 3000000000 is in
                // JavaScript; where an int is wanted it is an error, since C++ would
                // quietly wrap it.
                if e.is_int && (e.num > 2147483647.0 || e.num < -2147483648.0) {
                    if want.kind == TypeKind::Int {
                        let num = super::cfmt::format_f0(e.num);
                        self.d.error(e.loc, format!("the whole number {num} is too big for an int, which holds -2147483648 to 2147483647; use a real"));
                        return set(e, Type::of(TypeKind::Int));
                    }
                    e.is_int = false;
                }
                let t = if e.is_int && want.kind != TypeKind::Real { TypeKind::Int } else { TypeKind::Real };
                set(e, Type::of(t))
            }

            ExprKind::BoolLit => set(e, Type::of(TypeKind::Bool)),

            ExprKind::StringLit => {
                // `/[0-9]+/g`: a regexp, compiled here into a matcher.
                if e.op.starts_with('/') {
                    let flags = e.op[1..].to_string();
                    let text = e.text.clone();
                    e.regex = self.regex_literal(f, e.loc, &text, &flags);
                    let t = self.regexp_type(f, e.regex);
                    return set(e, t);
                }
                if want.kind == TypeKind::Struct && want.name == "image" {
                    // As a colour is written as a string of hex, an image is its source.
                    e.coerced_image = true;
                    return set(e, want);
                }
                if want.kind == TypeKind::Color {
                    let Some(v) = parse_color(&e.text, e.css_color).or_else(|| parse_color_name(&e.text)) else {
                        self.d.error(
                            e.loc,
                            format!("'{}' is not a colour; write #rgb, #rgba, #rrggbb or #rrggbbaa, or a name such as \"steelblue\" or \"transparent\"", e.text),
                        );
                        return set(e, Type::of(TypeKind::Color));
                    };
                    e.coerced_color = true;
                    e.color_val = v;
                    return set(e, Type::of(TypeKind::Color));
                }
                set(e, Type::of(TypeKind::String))
            }

            ExprKind::Interp => {
                for p in &mut e.parts {
                    if !p.is_expr {
                        continue;
                    }
                    let Some(x) = p.expr.as_deref_mut() else { continue };
                    let mut sub = env.clone();
                    sub.length = false;
                    let t = self.check(f, x, &mut sub, Type::default());
                    // A date and a regexp have no fields to write (S4-8).
                    let msg = if t.kind == TypeKind::Struct && t.name == "date" {
                        Some("a date cannot be interpolated; write it out with Dil.formatDate or Dil.formatDateTime".to_string())
                    } else if t.kind == TypeKind::Struct && t.name == "regexp" {
                        Some("a regexp cannot be interpolated; interpolate its source, as in {re.source}".to_string())
                    } else if t.kind == TypeKind::Struct {
                        Some(format!("a {} cannot be interpolated; interpolate its fields, as in {{p.x}}", t.name))
                    } else if t.kind == TypeKind::List {
                        Some("a list cannot be interpolated; interpolate its length or an element, as in {xs.length}".to_string())
                    } else if t.kind == TypeKind::Map {
                        Some("a map cannot be interpolated; interpolate its length or a value, as in {m.length} or {m[k]}".to_string())
                    } else if t.kind == TypeKind::Handle {
                        Some("a handle cannot be interpolated; interpolate one of its properties, or whether it is valid".to_string())
                    } else {
                        None
                    };
                    if let Some(m) = msg {
                        self.d.error(x.loc, m);
                    }
                }
                set(e, Type::of(TypeKind::String))
            }

            ExprKind::Ident => {
                // Where an `element` is wanted, a bare id names one -- `stack.push(detail)`,
                // `initialItem: home` -- rather than reading a property of it.
                if want.kind == TypeKind::Element {
                    let t = self.element_ref(f, e, env);
                    if t.kind == TypeKind::Element {
                        return t;
                    }
                }
                // A native object's id where its type (or a base of it) is wanted: the
                // object it holds, `profileModel: model`.
                if want.kind == TypeKind::Native {
                    let t = self.native_object_ref(f, e, env);
                    if t.kind == TypeKind::Native {
                        return t;
                    }
                }
                self.ident(f, e, env)
            }

            ExprKind::Member => {
                // `elide: Label.ElideRight` on a control that takes the name as a string --
                // Label's elide, wrapMode and alignments -- is that name, as written.
                if want.kind == TypeKind::String && text_enum_as_string(e) {
                    return set(e, Type::of(TypeKind::String));
                }
                self.member(f, e, env)
            }

            ExprKind::Call => {
                // Only a statement may call something that returns nothing; it calls
                // call() directly.
                let t = self.call(f, e, env);
                if t.kind == TypeKind::Void {
                    // (A list's push() is its append by now: both are named.)
                    if e.callee == Callee::ListMethod && e.text == "append" {
                        self.d.error(e.loc, "a list's append (push) returns nothing, so there is no value to use here; its length is xs.length");
                    } else {
                        self.d.error(e.loc, format!("'{}' returns nothing, so there is no value to use here", e.text));
                    }
                    return set(e, Type::default());
                }
                t
            }

            ExprKind::Unary => self.unary(f, e, env, want),

            ExprKind::Binary => self.binary(f, e, env, want),

            ExprKind::Ternary => {
                let mut cond = env.clone();
                cond.length = false;
                let ct = self.check(f, &mut e.a[0], &mut cond, Type::of(TypeKind::Bool));
                if !as_condition(f, &mut e.a[0], &ct) {
                    self.d.error(e.a[0].loc, format!("the condition of '?:' must be a bool, not {}", type_name(&ct)));
                }
                let mut at = self.check(f, &mut e.a[1], env, want.clone());
                let bwant = if want.kind != TypeKind::Unknown { want.clone() } else { at.clone() };
                let mut bt = self.check(f, &mut e.a[2], env, bwant);
                // Each branch to what the value is given to: `text: n > 0 ? n
                // : "none"` (S4-3). Only where the two would not unify, so a ternary that
                // is fine as it is stays as it is.
                let scalar = |t: &Type| matches!(t.kind, TypeKind::String | TypeKind::Int | TypeKind::Real | TypeKind::Bool);
                if at != bt && scalar(&at) && scalar(&bt) && scalar(&want) && !(type_is_number(&at) && type_is_number(&bt)) {
                    at = self.converted(f, &mut e.a[1], &at, &want);
                    bt = self.converted(f, &mut e.a[2], &bt, &want);
                }
                let t = self.unify(at, bt, e.loc, "the two branches of '?:'");
                set(e, t)
            }

            ExprKind::StructLit => self.struct_lit(f, e, env, &want),

            ExprKind::Stmts => self.block_binding(f, e, env, &want),

            ExprKind::ListLit => self.list_lit(f, e, env, &want),

            ExprKind::Index => self.index_expr(f, e, env),
        }
    }

    /// check_as_is()'s Unary case.
    fn unary(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, want: Type) -> Type {
        let set = |e: &mut Expr, k: TypeKind| {
            e.ty = Type::of(k);
            e.ty.clone()
        };
        match e.op.as_str() {
            "?" => return set(e, TypeKind::Bool),                             // made by as_condition(), already checked
            "int" => return set(e, TypeKind::Int),                            // made by check()'s conversion, already checked
            "strnum" | "strnum_js" | "jsnum" => return set(e, TypeKind::Real), // made by a comparison or Number(), already checked
            "fnset" | "fnunset" => return set(e, TypeKind::Bool),             // made by binary()
            "strcolor" => return set(e, TypeKind::Color),                     // made by check()'s conversion
            _ => {}
        }
        // `-2147483648`: the one int whose digits alone are too big for one, folded before
        // the literal is range-checked (E1-17).
        if e.op == "-" && e.a.len() == 1 && e.a[0].kind == ExprKind::Number && e.a[0].is_int && e.a[0].unit == Unit::None && e.a[0].num == 2147483648.0 {
            let at = e.loc;
            let mut n = std::mem::take(&mut e.a[0]);
            n.num = -2147483648.0;
            n.loc = at;
            *e = n;
            return self.check_as_is(f, e, env, want);
        }
        // `~x`: the bits of an int flipped, JavaScript's 32-bit way.
        if e.op == "~" {
            {
                let side = &mut e.a[0];
                if side.kind == ExprKind::Number && side.unit == Unit::None && side.num == side.num.floor() && side.num >= 0.0 && side.num <= 4294967295.0 {
                    side.num = (side.num as u32) as i32 as f64;
                    side.is_int = true;
                }
            }
            let t = self.check(f, &mut e.a[0], env, Type::of(TypeKind::Int));
            if t.kind != TypeKind::Int && t.kind != TypeKind::Unknown {
                self.d.error(e.loc, format!("'~' flips the bits of an int, not {}", type_name(&t)));
            } else if e.a[0].kind == ExprKind::Number && e.a[0].is_int {
                e.num = (!((e.a[0].num as i64) as u32)) as i32 as f64;
                e.kind = ExprKind::Number;
                e.is_int = true;
                e.op.clear();
                e.a.clear();
            }
            return set(e, TypeKind::Int);
        }
        let w = if e.op == "!" { Type::of(TypeKind::Bool) } else { want };
        let t = self.check(f, &mut e.a[0], env, w);
        if e.op == "!" {
            if !as_condition(f, &mut e.a[0], &t) {
                self.d.error(e.loc, format!("'!' needs a bool, not {}", type_name(&t)));
            }
            return set(e, TypeKind::Bool);
        }
        // JavaScript's unary `+`: a number as it is, a string the number it reads as
        // (dilc review 2026-10-19). The node goes.
        if e.op == "+" && (type_is_number(&t) || t.kind == TypeKind::String || t.kind == TypeKind::Unknown) {
            let mut r = t.clone();
            if t.kind == TypeKind::String {
                r = self.converted(f, &mut e.a[0], &t, &Type::of(TypeKind::Real));
            }
            let inner = e.a.remove(0);
            *e = inner;
            return r;
        }
        if !type_is_number(&t) && t.kind != TypeKind::Unknown {
            self.d.error(e.loc, format!("unary '{}' needs a number, not {}", e.op, type_name(&t)));
        }
        e.ty = t.clone();
        t
    }

    pub fn struct_lit(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, want: &Type) -> Type {
        // `{ "text/plain": s }` where a map with string keys goes -- an object literal
        // for Drag.mimeData: a map literal.
        if e.text.is_empty()
            && want.kind == TypeKind::Map
            && want.key.as_ref().is_some_and(|k| k.kind == TypeKind::String)
            && let Some(elem) = want.elem.as_deref()
        {
            let mut given = BTreeSet::new();
            for i in 0..e.a.len().min(e.fields.len()) {
                let mut sub = env.clone();
                sub.length = false;
                if !given.insert(e.fields[i].clone()) {
                    self.d.error(e.a[i].loc, format!("key \"{}\" is given twice", e.fields[i]));
                }
                let got = self.check_assign(f, &mut e.a[i], &mut sub, elem);
                let what = format!("key \"{}\"", e.fields[i]);
                self.require_assignable(f, &got, elem, e.a[i].loc, &what);
            }
            e.ty = want.clone();
            return want.clone();
        }
        // `{}` where any other map goes is that map, empty: only map<string, T> took it, and
        // a map<int, string> was told about struct literals (dilc review 2027-01-01). With
        // keys, they are strings: said as that.
        if e.text.is_empty() && want.kind == TypeKind::Map && want.key.is_some() && want.elem.is_some() {
            if e.a.is_empty() {
                e.ty = want.clone();
                return want.clone();
            }
            self.d.error(e.loc, format!("a map written out, as in {{ \"a\": 1 }}, has strings for keys; a {} starts empty, {{}}, and takes its values one by one, as in m[key] = value", type_name(want)));
            for a in &mut e.a {
                self.check(f, a, env, Type::default());
            }
            e.ty = Type::default();
            return e.ty.clone();
        }
        // `{ name: "Fig" }`: the struct is whatever is wanted here.
        if e.text.is_empty() {
            if want.kind == TypeKind::Struct && want.st.is_some() {
                e.text = want.name.clone();
            } else {
                self.d.error(e.loc, "a struct literal written without its type, as in { a: 1 }, takes its type from where it goes; name it here, as in Pair { a: 1 }");
                for a in &mut e.a {
                    self.check(f, a, env, Type::default());
                }
                e.ty = Type::default();
                return e.ty.clone();
            }
        }
        let Some(&sid) = self.decl.structs.get(&e.text) else {
            let m = if self.decl.enums.contains_key(&e.text) {
                format!("'{0}' is an enum; write one of its values, as in {0}.Name", e.text)
            } else {
                format!("unknown struct '{}'{}", e.text, super::did_you_mean::did_you_mean(&e.text, &self.struct_candidates()))
            };
            self.d.error(e.loc, m);
            for a in &mut e.a {
                self.check(f, a, env, Type::default());
            }
            e.ty = Type::default();
            return e.ty.clone();
        };

        let mut given = BTreeSet::new();
        for i in 0..e.a.len().min(e.fields.len()) {
            let mut sub = env.clone();
            sub.length = false;
            let sd = super::declare::struct_decl(f, sid);
            let Some(fd) = find_field(sd, &e.fields[i]).cloned() else {
                let m = format!("'{}' has no field '{}'", sd.name, e.fields[i]);
                self.d.error(e.a[i].loc, m);
                self.check(f, &mut e.a[i], &mut sub, Type::default());
                continue;
            };
            if !given.insert(fd.name.clone()) {
                self.d.error(e.a[i].loc, format!("field '{}' is given twice", fd.name));
            }
            let got = self.check_assign(f, &mut e.a[i], &mut sub, &fd.ty);
            let what = format!("field '{}'", fd.name);
            self.require_assignable(f, &got, &fd.ty, e.a[i].loc, &what);
        }
        e.ty = struct_type(f, sid);
        e.ty.clone()
    }

    /// [1, 2, 3]. Its type comes from where it goes when that is known, which is the only
    /// way an empty one gets a type; otherwise from its elements.
    pub fn list_lit(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, want: &Type) -> Type {
        let typed = want.kind == TypeKind::List && want.elem.is_some();
        let mut elem = if typed { want.elem.as_deref().cloned().unwrap_or_default() } else { Type::default() };

        if e.a.is_empty() {
            if typed {
                e.ty = want.clone();
                return want.clone();
            }
            // Empty flags: `options: windows ? FileDialog.DontUseNativeDialog : []`.
            if want.kind == TypeKind::Int {
                e.kind = ExprKind::Number;
                e.num = 0.0;
                e.is_int = true;
                e.ty = Type::of(TypeKind::Int);
                return e.ty.clone();
            }
            self.d.error(e.loc, "an empty list needs its type from where it goes, as in let xs: list<int> = []");
            e.ty = Type::default();
            return e.ty.clone();
        }

        for a in &mut e.a {
            let mut sub = env.clone();
            sub.length = false;
            if typed {
                let got = self.check_assign(f, a, &mut sub, &elem);
                let what = format!("an element of a {}", type_name(want));
                self.require_assignable(f, &got, &elem, a.loc, &what);
                continue;
            }
            // Its own elements decide: each as it is written, so [1, 2.5] is a list of
            // reals -- not of ints, the 2.5 cut down to the type the 1 before it set. (The
            // emitter writes an int in a list<real> as a double.)
            let mut got = self.check(f, a, &mut sub, elem.clone());
            if elem.kind == TypeKind::Int && got.kind == TypeKind::Real {
                elem = Type::of(TypeKind::Real);
                continue;
            }
            if elem.kind != TypeKind::Unknown {
                got = self.converted(f, a, &got, &elem);
            }
            elem = self.unify(elem, got, a.loc, "the elements of a list");
        }
        e.ty = if elem.kind == TypeKind::Unknown || elem.kind == TypeKind::Void {
            Type::default()
        } else if typed {
            want.clone()
        } else {
            Type::list_of(elem)
        };
        e.ty.clone()
    }

    /// `m[i]` and `m.length` on a match: e.a[0] becomes `m.captures`, already checked, so
    /// the list rules take over.
    pub fn wrap_captures(&self, f: &File, e: &mut Expr) {
        let mt = e.a[0].ty.clone();
        let st = mt.st.expect("a match's type is a struct");
        let index = super::declare::struct_decl(f, st).fields.iter().position(|x| x.name == "captures");
        let inner = std::mem::take(&mut e.a[0]);
        let mut m = Expr::new(ExprKind::Member, inner.loc);
        m.text = "captures".into();
        m.r#ref = Ref::Field;
        m.field = index.map(|i| FieldRef { st, index: i as u32 });
        m.ty = Type::list_of(Type::of(TypeKind::String));
        m.a.push(inner);
        e.a[0] = m;
    }

    pub fn index_expr(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        let mut sub = env.clone();
        sub.length = false;
        let mut lt = self.check(f, &mut e.a[0], &mut sub, Type::default());
        if is_regex_match(f, &lt) {
            self.wrap_captures(f, e);
            lt = e.a[0].ty.clone();
        }
        // A map is indexed by its key type, not always int; a miss reads
        // as the value type's default rather than logging `index_out_of_range` -- a
        // JS-style `map[missingKey]` is routine, not a bug (see dil::map_get, dil_emit.cpp).
        if lt.kind == TypeKind::Map {
            let want_key = lt.key.as_deref().cloned().unwrap_or_default();
            let ix = self.check(f, &mut e.a[1], &mut sub, want_key.clone());
            if want_key.kind != TypeKind::Unknown && ix.kind != want_key.kind && ix.kind != TypeKind::Unknown {
                self.d.error(e.a[1].loc, format!("a {}'s key is {}, not {}", type_name(&lt), type_name(&want_key), type_name(&ix)));
            }
            e.ty = lt.elem.as_deref().cloned().unwrap_or_default();
            return e.ty.clone();
        }
        let ix = self.check(f, &mut e.a[1], &mut sub, Type::of(TypeKind::Int));
        if ix.kind != TypeKind::Int && ix.kind != TypeKind::Unknown {
            let tip = if ix.kind == TypeKind::Real { "; '/' always gives a real, so write Math.floor(...) around it" } else { "" };
            self.d.error(e.a[1].loc, format!("an index is an int, not {}{tip}", type_name(&ix)));
        }
        if lt.kind == TypeKind::Unknown {
            e.ty = Type::default();
            return e.ty.clone();
        }
        let Some(el) = lt.elem.as_deref().filter(|_| lt.kind == TypeKind::List) else {
            self.d.error(e.loc, format!("only a list or a map can be indexed, not {}", type_name(&lt)));
            e.ty = Type::default();
            return e.ty.clone();
        };
        e.ty = el.clone();
        e.ty.clone()
    }
}

/// note_platform_read(): a platform fact a global's binding reads, each once.
pub fn note_platform_read(reads: &mut Vec<i32>, row: i32) {
    if !reads.contains(&row) {
        reads.push(row);
    }
}
