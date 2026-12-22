//! Affine sizes (dil_sema.cpp 16655..16822): Affine, literal_number(), has_percent(),
//! has_fnset(), affine().
//!
//! width:/height: compile to `frac * available + off`. The expression must be linear in its
//! percentage literals, which is what makes that split exact: the offset is the expression
//! with every percentage read as 0, and the fraction is what the percentages add on top.

use super::run::Sema;
use crate::ast::*;

#[derive(Clone, Copy, Debug)]
pub struct Affine {
    pub has_pct: bool,
    /// the fraction is known at compile time
    pub frac_const: bool,
    pub frac: f64,
    /// nothing but percentages: the offset is 0
    pub off_zero: bool,
}

impl Default for Affine {
    fn default() -> Self {
        Affine { has_pct: false, frac_const: true, frac: 0.0, off_zero: false }
    }
}

pub fn literal_number(e: &Expr) -> Option<f64> {
    if e.kind == ExprKind::Number && e.unit == Unit::None {
        return Some(e.num);
    }
    if e.kind == ExprKind::Unary && e.op == "-" {
        return literal_number(&e.a[0]).map(|v| -v);
    }
    None
}

pub fn has_percent(e: &Expr) -> bool {
    if e.kind == ExprKind::Number && e.unit == Unit::Percent {
        return true;
    }
    e.a.iter().any(has_percent) || e.parts.iter().any(|p| p.is_expr && p.expr.as_deref().is_some_and(has_percent))
}

/// Whether binary() turned a `f != null` on a `property function f(): null` anywhere inside
/// into its fnset/fnunset test.
pub fn has_fnset(e: &Expr) -> bool {
    if e.kind == ExprKind::Unary && (e.op == "fnset" || e.op == "fnunset") {
        return true;
    }
    e.a.iter().any(has_fnset) || e.parts.iter().any(|p| p.is_expr && p.expr.as_deref().is_some_and(has_fnset))
}

impl Sema<'_> {
    pub fn affine(&mut self, e: &mut Expr) -> Affine {
        let mut r = Affine::default();
        match e.kind {
            ExprKind::Number => {
                if e.unit == Unit::Percent {
                    r.has_pct = true;
                    r.frac = e.num / 100.0;
                    r.off_zero = true;
                }
                return r;
            }
            ExprKind::Unary if e.op == "-" => {
                r = self.affine(&mut e.a[0]);
                r.frac = -r.frac;
                return r;
            }
            ExprKind::Binary if e.op == "+" || e.op == "-" => {
                let x = self.affine(&mut e.a[0]);
                let y = self.affine(&mut e.a[1]);
                r.has_pct = x.has_pct || y.has_pct;
                r.frac_const = x.frac_const && y.frac_const;
                r.frac = if e.op == "+" { x.frac + y.frac } else { x.frac - y.frac };
                r.off_zero = x.off_zero && y.off_zero;
                return r;
            }
            ExprKind::Binary if e.op == "*" => {
                let x = self.affine(&mut e.a[0]);
                let y = self.affine(&mut e.a[1]);
                if x.has_pct && y.has_pct {
                    self.d.error(e.loc, "a percentage times a percentage is not a length");
                    return r;
                }
                if !x.has_pct && !y.has_pct {
                    return r;
                }
                let (p, k) = if x.has_pct { (x, &e.a[1]) } else { (y, &e.a[0]) };
                r.has_pct = true;
                r.off_zero = p.off_zero;
                match literal_number(k) {
                    Some(kv) => {
                        r.frac_const = p.frac_const;
                        r.frac = p.frac * kv;
                    }
                    None => r.frac_const = false,
                }
                return r;
            }
            ExprKind::Binary if e.op == "/" => {
                if has_percent(&e.a[1]) {
                    self.d.error(e.loc, "cannot divide by a percentage");
                    return r;
                }
                let x = self.affine(&mut e.a[0]);
                if !x.has_pct {
                    return r;
                }
                r.has_pct = true;
                r.off_zero = x.off_zero;
                match literal_number(&e.a[1]).filter(|&kv| kv != 0.0) {
                    Some(kv) => {
                        r.frac_const = x.frac_const;
                        r.frac = x.frac / kv;
                    }
                    None => r.frac_const = false,
                }
                return r;
            }
            ExprKind::Ternary => {
                if has_percent(&e.a[0]) {
                    self.d.error(e.a[0].loc, "a percentage cannot be part of a condition");
                    return r;
                }
                let x = self.affine(&mut e.a[1]);
                let y = self.affine(&mut e.a[2]);
                r.has_pct = x.has_pct || y.has_pct;
                r.frac_const = x.frac_const && y.frac_const && x.frac == y.frac;
                r.frac = x.frac;
                r.off_zero = x.off_zero && y.off_zero;
                return r;
            }
            _ => {}
        }
        // A comparison, a call, an interpolation: none is linear in a percentage, so one
        // inside it has no meaning as a length.
        if has_percent(e) {
            self.d.error(e.loc, "inside width:/height:, a percentage may only be added, subtracted, negated, or multiplied or divided by a number");
        }
        r
    }
}
