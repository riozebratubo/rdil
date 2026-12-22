//! Builtins, the operators (dil_sema.cpp 37786..38266): call_later(), table_flags(),
//! nullish(), binary().

use super::blocks::clone_expr;
use super::check::{as_condition, wrap};
use super::did_you_mean::did_you_mean;
use super::env::Env;
use super::lookup::find_id;
use super::members::comp_func;
use super::run::Sema;
use super::types::{compatible, is_date, is_regex_match};
use crate::ast::*;
use crate::parser::{type_is_number, type_name};

fn set(e: &mut Expr, t: Type) -> Type {
    e.ty = t;
    e.ty.clone()
}

/// Whether `x` calls anything.
fn calls(x: &Expr) -> bool {
    x.kind == ExprKind::Call || x.a.iter().any(calls) || x.object.as_deref().is_some_and(calls)
}

/// `e` negated: a Unary "!" over it, of type bool.
fn negate(m: Expr) -> Expr {
    let mut neg = Expr::new(ExprKind::Unary, m.loc);
    neg.op = "!".into();
    neg.ty = Type::of(TypeKind::Bool);
    neg.a.push(m);
    neg
}

impl Sema<'_> {
    /// Dil.callLater(refresh): runs a function of this component once, at the end of the
    /// frame. Its argument is the function's name, not a call.
    pub fn call_later(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> Type {
        if e.a.len() != 1 || e.a[0].kind != ExprKind::Ident {
            self.d.error(e.loc, "'Dil.callLater' takes the name of a function of this component, as in Dil.callLater(refresh)");
            for a in &mut e.a {
                self.check(f, a, env, Type::default());
            }
            return set(e, Type::of(TypeKind::Void));
        }

        let name = e.a[0].text.clone();
        let fi = env.comp.and_then(|c| f.components[c.idx()].funcs.iter().rposition(|x| x.name == name).map(|i| (c, i)));
        if fi.is_some() && name.starts_with("dil_arrow") {
            let at = clone_expr(&e.a[0]);
            self.arrow_captures(f, &at, env); // `Dil.callLater(() => take(n))`
        }
        let Some((c, i)) = fi else {
            let m = format!("no function named '{name}'{}", did_you_mean(&name, &self.fn_candidates(f)));
            self.d.error(e.a[0].loc, m);
            return set(e, Type::of(TypeKind::Void));
        };
        if !f.components[c.idx()].funcs[i].params.is_empty() {
            self.d.error(e.a[0].loc, format!("'{name}' takes parameters, so it cannot be called later; call a function that takes none"));
            return set(e, Type::of(TypeKind::Void));
        }

        e.a[0].r#ref = Ref::None;
        e.a[0].ty = Type::of(TypeKind::Void);
        let fr = comp_func(c, i);
        e.func = Some(fr);

        if env.info {
            let later = &mut self.current_info.as_mut().expect("an Info").later;
            let at = later.iter().position(|x| *x == fr).unwrap_or(later.len());
            e.prop_index = at as i32;
            // One bit of a 64-bit word each (dilc review 2026-10-19 E2-5).
            if at == later.len() && later.len() >= 64 {
                self.d.error(
                    e.a[0].loc,
                    format!("a component can queue at most 64 different functions with Dil.callLater, and 64 others already are; '{name}' is one too many -- call one function that does several things"),
                );
                return set(e, Type::of(TypeKind::Void));
            }
            if at == later.len() {
                later.push(fr);
            }
        }

        // Scheduling work is a write: a binding that did it would change what the frame
        // does.
        if env.fn_ >= 0 {
            self.wrote(env, &format!("schedules '{name}' with Dil.callLater"));
        } else if env.slot.is_some() {
            self.d.error(e.loc, "a binding cannot use Dil.callLater; call it from a handler");
        }
        set(e, Type::of(TypeKind::Void))
    }

    /// `TableView.AlignLeft | TableView.AlignTop`: each side a TableView position, or
    /// another such join; the whole becomes its number.
    pub fn table_flags(&mut self, f: &mut File, e: &mut Expr, env: &mut Env) -> bool {
        let shadowed = env.info && self.current_info.as_ref().and_then(|i| find_id(f, i, "TableView", env.elem)).is_some();
        fn flag(x: &Expr, shadowed: bool) -> bool {
            if x.kind == ExprKind::Binary && x.op == "|" {
                return flag(&x.a[0], shadowed) && flag(&x.a[1], shadowed);
            }
            x.kind == ExprKind::Member && !x.a.is_empty() && x.a[0].kind == ExprKind::Ident && x.a[0].text == "TableView" && !shadowed
        }
        if !flag(e, shadowed) {
            return false;
        }
        let mut bits = 0i32;
        let mut ok = true;
        fn fold(s: &mut Sema, f: &mut File, x: &mut Expr, env: &mut Env, bits: &mut i32, ok: &mut bool) {
            if x.kind == ExprKind::Binary {
                let (l, r) = x.a.split_at_mut(1);
                fold(s, f, &mut l[0], env, bits, ok);
                fold(s, f, &mut r[0], env, bits, ok);
                return;
            }
            let t = s.check(f, x, env, Type::of(TypeKind::Int));
            if x.kind == ExprKind::Number {
                *bits |= x.num as i32;
            } else if t.kind != TypeKind::Unknown {
                *ok = false;
            }
        }
        fold(self, f, e, env, &mut bits, &mut ok);
        if !ok {
            return false;
        }
        e.kind = ExprKind::Number;
        e.num = bits as f64;
        e.is_int = true;
        e.op.clear();
        e.a.clear();
        true
    }

    /// `a ?? b`, JavaScript's nullish coalescing, as DIL models null: a handle naming
    /// nothing (`h.valid` false), a null native object, a failed match (re.exec(s)) are
    /// null, and `a ?? b` is `a` when it is not, else `b` -- written `a ? a : b` over a's
    /// truth. Every other DIL value is never null, so there `a ?? b` is `a` (b is still
    /// checked); `null ?? b` and `undefined ?? b` are b (dilc review 2026-10-19,
    ///).
    pub fn nullish(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, want: &Type) -> Type {
        {
            let l = &e.a[0];
            if l.kind == ExprKind::Ident && (l.text == "null" || l.text == "undefined") && !self.is_local_or_param(env, &l.text) {
                let r = e.a.remove(1);
                *e = r;
                return self.check(f, e, env, want.clone());
            }
        }
        let can_be_null = |f: &File, t: &Type| t.kind == TypeKind::Handle || t.kind == TypeKind::Native || is_regex_match(f, t);

        // `a?.b ?? c`: c when a is null, as JavaScript gives it -- a's truth tested, then
        // the chain read. The `?.` nearest the start of the chain is the one that can stop
        // it.
        {
            let mut link: Option<&Expr> = None;
            let mut x = Some(&e.a[0]);
            while let Some(y) = x {
                if y.optional_chain {
                    link = Some(y);
                }
                if (y.kind == ExprKind::Member || y.kind == ExprKind::Index) && !y.a.is_empty() {
                    x = Some(&y.a[0]);
                } else if y.kind == ExprKind::Call && y.object.is_some() {
                    x = y.object.as_deref();
                } else {
                    break;
                }
            }
            let base = link.and_then(|l| if l.kind == ExprKind::Call { l.object.as_deref() } else { l.a.first() });
            if let Some(base) = base
                && !calls(base)
            {
                let mut test = clone_expr(base);
                let base = clone_expr(base);
                let bt = self.peek_type(f, &base, env);
                if can_be_null(f, &bt) || bt.kind == TypeKind::Unknown {
                    let tt = self.check(f, &mut test, env, Type::default());
                    if can_be_null(f, &tt) {
                        as_condition(f, &mut test, &tt);
                        let mut t = Expr::new(ExprKind::Ternary, e.loc);
                        let chain = std::mem::take(&mut e.a[0]);
                        let other = std::mem::take(&mut e.a[1]);
                        t.a.push(test);
                        t.a.push(chain);
                        t.a.push(other);
                        *e = t;
                        let at = self.check(f, &mut e.a[1], env, want.clone());
                        let owant = if want.kind != TypeKind::Unknown { want.clone() } else { at.clone() };
                        let ot = self.check(f, &mut e.a[2], env, owant);
                        let u = self.unify(at, ot, e.loc, "the two sides of '??'");
                        return set(e, u);
                    }
                }
            }
        }

        let again = clone_expr(&e.a[0]);
        let lt = self.check(f, &mut e.a[0], env, want.clone());
        let nullable = can_be_null(f, &lt);
        if !nullable {
            if lt.kind != TypeKind::Unknown {
                let rt = self.check(f, &mut e.a[1], env, lt.clone());
                let _ = self.unify(lt.clone(), rt, e.loc, "the two sides of '??'");
            }
            let left = e.a.remove(0);
            *e = left;
            return lt;
        }
        if calls(&again) {
            self.d.error(e.loc, "'??' reads its left side twice when it can be null, and this one calls a function; put it in a let first, as in let h = f(); h ?? other");
            return set(e, lt);
        }
        let mut t = Expr::new(ExprKind::Ternary, e.loc);
        let mut cond = std::mem::take(&mut e.a[0]);
        as_condition(f, &mut cond, &lt);
        let other = std::mem::take(&mut e.a[1]);
        t.a.push(cond);
        t.a.push(again);
        t.a.push(other);
        *e = t;
        let at = self.check(f, &mut e.a[1], env, want.clone());
        let bwant = if want.kind != TypeKind::Unknown { want.clone() } else { at.clone() };
        let bt = self.check(f, &mut e.a[2], env, bwant);
        let u = self.unify(at, bt, e.loc, "the two sides of '??'");
        set(e, u)
    }

    pub fn binary(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, want: Type) -> Type {
        let op = e.op.clone();
        let op = op.as_str();

        if op == "as" {
            return self.as_cast(f, e, env);
        }
        if op == "??" && e.a.len() == 2 {
            return self.nullish(f, e, env, &want);
        }

        // `x.anchors.left == undefined`: whether the edge follows no line, as asked of
        // an AnchorLine read back.
        if (op == "==" || op == "!=") && e.a.len() == 2 {
            for side in 0..2 {
                let n = &e.a[1 - side];
                let v = &e.a[side];
                const EDGES: &[&str] = &["left", "right", "horizontalCenter", "top", "bottom", "verticalCenter", "baseline"];
                let edge = EDGES.contains(&v.text.as_str());
                let on_anchors =
                    v.kind == ExprKind::Member && edge && !v.a.is_empty() && ((v.a[0].kind == ExprKind::Member && v.a[0].text == "anchors") || (v.a[0].kind == ExprKind::Ident && v.a[0].text == "anchors"));
                if n.kind != ExprKind::Ident || n.text != "undefined" || !on_anchors {
                    continue;
                }
                let mut sub = env.clone();
                sub.length = false;
                self.check(f, &mut e.a[side], &mut sub, Type::default());
                let mut m = e.a.remove(side);
                if op == "==" {
                    m = negate(m);
                }
                *e = m;
                return set(e, Type::of(TypeKind::Bool));
            }
        }

        // `m != null` after re.exec(s): whether it matched, as JavaScript's null-or-array
        // says it.
        if (op == "==" || op == "!=") && e.a.len() == 2 {
            for side in 0..2 {
                let n = &e.a[1 - side];
                if n.kind != ExprKind::Ident || n.text != "null" {
                    continue;
                }
                let v = clone_expr(&e.a[side]);
                let pt = self.peek_type(f, &v, env);
                if !(is_regex_match(f, &pt) || (v.kind == ExprKind::Call && v.text == "exec")) {
                    continue;
                }
                let mut sub = env.clone();
                sub.length = false;
                let vt = self.check(f, &mut e.a[side], &mut sub, Type::default());
                if !is_regex_match(f, &vt) {
                    if vt.kind != TypeKind::Unknown {
                        self.d.error(e.loc, format!("null is compared with a match, re.exec(s), not {}", type_name(&vt)));
                    }
                    return set(e, Type::of(TypeKind::Bool));
                }
                let mut m = e.a.remove(side);
                let mt = m.ty.clone();
                as_condition(f, &mut m, &mt);
                if op == "==" {
                    m = negate(m);
                }
                *e = m;
                return set(e, Type::of(TypeKind::Bool));
            }
        }

        // `backButtonAction != null`: whether an instance gave the component's `property
        // function backButtonAction(): null` a body.
        if matches!(op, "==" | "!=" | "===" | "!==")
            && let Some(c) = env.comp
            && e.a.len() == 2
        {
            for side in 0..2 {
                let fx = &e.a[side];
                let n = &e.a[1 - side];
                if fx.kind != ExprKind::Ident || n.kind != ExprKind::Ident || n.text != "null" || self.is_local_or_param(env, &fx.text) {
                    continue;
                }
                if let Some(fd) = f.components[c.idx()].funcs.iter().find(|fd| fd.name == fx.text && fd.nullable) {
                    let set_ = op == "!=" || op == "!==";
                    let mut w = Expr::new(ExprKind::Unary, e.loc);
                    w.op = if set_ { "fnset" } else { "fnunset" }.into();
                    w.text = fd.name.clone();
                    w.ty = Type::of(TypeKind::Bool);
                    *e = w;
                    return e.ty.clone();
                }
            }
        }

        // TableView's position flags, joined.
        if op == "|" && self.table_flags(f, e, env) {
            return set(e, Type::of(TypeKind::Int));
        }

        // `Popup.CloseOnEscape | Popup.CloseOnPressOutside`, and `(flags & mask) != 0`: bits
        // of whole numbers. Alignment's and TableView's flags were read before this, where
        // they are written.
        if matches!(op, "|" | "&" | "^" | "<<" | ">>" | ">>>") {
            // JavaScript's bitwise operators work on 32-bit signed values: a flag written as
            // 0x80000000 is -2147483648 to them, and a result never leaves int range -- save
            // `>>>`'s, which is unsigned: below.
            for side in &mut e.a {
                if side.kind == ExprKind::Number && side.unit == Unit::None && side.num == side.num.floor() && side.num >= 0.0 && side.num <= 4294967295.0 {
                    side.num = (side.num as u32) as i32 as f64;
                    side.is_int = true;
                }
            }
            let a = self.check(f, &mut e.a[0], env, Type::of(TypeKind::Int));
            let b = self.check(f, &mut e.a[1], env, Type::of(TypeKind::Int));
            let bad = |t: &Type| t.kind != TypeKind::Int && t.kind != TypeKind::Unknown;
            if bad(&a) || bad(&b) {
                let why = if op == "|" || op == "&" || op == "^" {
                    "joins whole numbers: flag constants such as Popup.CloseOnEscape, or ints"
                } else {
                    "shifts the bits of an int, by an int"
                };
                self.d.error(e.loc, format!("'{op}' {why}"));
                return set(e, Type::of(TypeKind::Int));
            }
            // `x >>> n` is JavaScript's unsigned shift: -1 >>> 0 is 4294967295, which an
            // int cannot hold. Shifted by a constant 1 to 31 it always fits, and stays an
            // int; by anything else it is a real.
            let unsigned_real = op == ">>>" && !(e.a[1].kind == ExprKind::Number && e.a[1].is_int && ((e.a[1].num as i64) & 31) != 0);
            // Two constants are one: what the property would be given either way.
            if e.a[0].kind == ExprKind::Number && e.a[1].kind == ExprKind::Number && e.a[0].is_int && e.a[1].is_int {
                let x = (e.a[0].num as i64) as u32;
                let y = (e.a[1].num as i64) as u32;
                let s = y & 31;
                let v = match op {
                    "|" => (x | y) as i32 as f64,
                    "&" => (x & y) as i32 as f64,
                    "^" => (x ^ y) as i32 as f64,
                    "<<" => (x << s) as i32 as f64,
                    ">>" => ((x as i32) >> s) as f64,
                    _ => {
                        if unsigned_real {
                            (x >> s) as f64
                        } else {
                            (x >> s) as i32 as f64
                        }
                    }
                };
                e.num = v;
                e.kind = ExprKind::Number;
                e.is_int = !unsigned_real;
                e.op.clear();
                e.a.clear();
            }
            return set(e, Type::of(if unsigned_real { TypeKind::Real } else { TypeKind::Int }));
        }

        if op == "&&" || op == "||" {
            let a = self.check(f, &mut e.a[0], env, Type::of(TypeKind::Bool));
            let b = self.check(f, &mut e.a[1], env, Type::of(TypeKind::Bool));
            // `name || "Unnamed"`, `n || 5`: two strings or two numbers give JavaScript's
            // answer, one of the two values, where no bool is wanted (dilc review
            // 2026-10-28b). The emitter tests the left one's truth once.
            let str_ = a.kind == TypeKind::String && b.kind == TypeKind::String;
            let num = type_is_number(&a) && type_is_number(&b);
            if want.kind != TypeKind::Bool && (str_ || num) {
                let k = if str_ {
                    TypeKind::String
                } else if a.kind == TypeKind::Int && b.kind == TypeKind::Int {
                    TypeKind::Int
                } else {
                    TypeKind::Real
                };
                return set(e, Type::of(k));
            }
            let ok_a = as_condition(f, &mut e.a[0], &a);
            let ok_b = as_condition(f, &mut e.a[1], &b);
            if !ok_a || !ok_b {
                self.d.error(e.loc, format!("'{op}' needs bools"));
            }
            return set(e, Type::of(TypeKind::Bool));
        }

        if matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=") {
            let mut a = self.check(f, &mut e.a[0], env, Type::default());
            let mut b = self.check(f, &mut e.a[1], env, a.clone());
            // `state == "open"`: a state's name, compared as a name.
            if a.kind == TypeKind::Enum && self.state_literal(f, &mut e.a[1], &a) {
                b = a.clone();
            } else if b.kind == TypeKind::Enum && self.state_literal(f, &mut e.a[0], &b) {
                a = b.clone();
            }
            // A string compared with a number is the number it reads as, as JavaScript
            // compares them: `roundedError > 0`, toFixed()'s text. JavaScript's reading:
            // text that is no number is NaN, so `"abc" == 0` is false (dilc review
            // 2026-10-19).
            if (a.kind == TypeKind::String && type_is_number(&b)) || (b.kind == TypeKind::String && type_is_number(&a)) {
                let left = a.kind == TypeKind::String;
                wrap(&mut e.a[if left { 0 } else { 1 }], ExprKind::Unary, "strnum_js", Type::of(TypeKind::Real));
                if left {
                    a = Type::of(TypeKind::Real);
                } else {
                    b = Type::of(TypeKind::Real);
                }
            }
            if a.kind != TypeKind::Unknown && b.kind != TypeKind::Unknown && !compatible(&a, &b) {
                self.d.error(e.loc, format!("cannot compare {} with {}", type_name(&a), type_name(&b)));
            } else if op != "==" && op != "!=" && a.kind != TypeKind::Unknown && !type_is_number(&a) && a.kind != TypeKind::String && !is_date(f, &a) {
                self.d.error(e.loc, format!("'{op}' orders numbers, strings and dates, not {}", type_name(&a)));
            }
            return set(e, Type::of(TypeKind::Bool));
        }

        let a = self.check(f, &mut e.a[0], env, want.clone());
        let b = self.check(f, &mut e.a[1], env, want);

        // "n = " + n: when either side is a string, '+' joins, and the other side is written
        // out as interpolation would write it -- Slint's rule and JavaScript's.
        if op == "+" && (a.kind == TypeKind::String || b.kind == TypeKind::String) {
            for side in &e.a {
                let t = &side.ty;
                if matches!(t.kind, TypeKind::Struct | TypeKind::List | TypeKind::Handle | TypeKind::Model | TypeKind::Native | TypeKind::Void) {
                    let tip = if t.kind == TypeKind::Struct && t.name == "date" {
                        "; write a date out with Dil.formatDate"
                    } else if t.kind == TypeKind::Struct && t.name == "regexp" {
                        "; join its source, re.source"
                    } else {
                        ""
                    };
                    self.d.error(side.loc, format!("'+' joins a string with a value that can be written out, not {}{tip}", type_name(t)));
                }
            }
            return set(e, Type::of(TypeKind::String));
        }
        // `width * App.setting("scale")`: in arithmetic other than '+', a string is the
        // number it reads as, as JavaScript takes it.
        let (mut na, mut nb) = (a.clone(), b.clone());
        for i in 0..2 {
            let other = if i == 0 { &b } else { &a };
            let t = if i == 0 { &mut na } else { &mut nb };
            if t.kind != TypeKind::String || !(type_is_number(other) || other.kind == TypeKind::String) {
                continue;
            }
            wrap(&mut e.a[i], ExprKind::Unary, "strnum", Type::of(TypeKind::Real));
            *t = Type::of(TypeKind::Real);
        }
        if (!type_is_number(&na) && na.kind != TypeKind::Unknown) || (!type_is_number(&nb) && nb.kind != TypeKind::Unknown) {
            self.d.error(e.loc, format!("'{op}' needs numbers"));
            return set(e, Type::of(TypeKind::Real));
        }
        // Division always widens: `1 / 2` should not silently be 0.
        if op == "/" {
            return set(e, Type::of(TypeKind::Real));
        }
        set(e, Type::of(if na.kind == TypeKind::Real || nb.kind == TypeKind::Real { TypeKind::Real } else { TypeKind::Int }))
    }
}
