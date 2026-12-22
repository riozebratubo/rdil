//! IntValidator, DoubleValidator, and the matcher behind RegularExpressionValidator
//! (dil_validator.cpp). The number validators answer Acceptable (a number, in range),
//! Intermediate (more typing or editing can still make it one) or Invalid (it cannot):
//! ASCII digits, '.' for the point, no group separators.
//!
//! DIL's `Validator*` is a value here: an editor owns its [`Validator`], and a binding on
//! the validator's `bottom` or `top` writes the editor's.

/// An edit that would leave the text Invalid is refused; Intermediate is allowed, and only
/// Acceptable makes `acceptableInput` true.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Invalid,
    Intermediate,
    Acceptable,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Validator {
    Int(IntValidator),
    Double(DoubleValidator),
    RegularExpression(RegexProgram),
}

impl Validator {
    pub fn validate(&self, text: &[u32]) -> State {
        match self {
            Validator::Int(v) => v.validate(text),
            Validator::Double(v) => v.validate(text),
            Validator::RegularExpression(p) => regex_state(p, text),
        }
    }
}

/// Digits with an optional sign, between bottom and top: a number out of range is
/// Intermediate while it has no more digits than a bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntValidator {
    pub bottom: i32,
    pub top: i32,
}

impl Default for IntValidator {
    fn default() -> IntValidator {
        IntValidator { bottom: i32::MIN, top: i32::MAX }
    }
}

fn digit(c: u32) -> bool {
    (b'0' as u32..=b'9' as u32).contains(&c)
}

/// Whole digits in the written form of a bound's magnitude.
fn whole_digits(bound: f64) -> usize {
    let mut m = bound.abs();
    let mut n = 1;
    while m >= 10.0 && n < 400 {
        m /= 10.0;
        n += 1;
    }
    n
}

/// A sign no number of the range can carry.
fn sign_unusable(sign: u32, bottom: f64, top: f64) -> bool {
    (sign == '-' as u32 && bottom >= 0.0) || (sign == '+' as u32 && top < 0.0)
}

impl IntValidator {
    pub fn validate(&self, s: &[u32]) -> State {
        let Some(&first) = s.first() else { return State::Intermediate };
        let signed = first == '+' as u32 || first == '-' as u32;
        let (bottom, top) = (self.bottom as f64, self.top as f64);
        if signed && sign_unusable(first, bottom, top) {
            return State::Invalid;
        }

        let digits = &s[signed as usize..];
        let mut value = 0i64;
        for &c in digits {
            if !digit(c) {
                return State::Invalid;
            }
            value = (value * 10 + (c - '0' as u32) as i64).min(100_000_000_000);
        }
        if digits.is_empty() {
            return State::Intermediate;
        }
        let negative = first == '-' as u32;
        if negative {
            value = -value;
        }
        let (low, high) = (self.bottom as i64, self.top as i64);
        if value >= low && value <= high {
            return State::Acceptable;
        }
        // More digits only take a negative further under, and nothing longer than the
        // bounds comes back down from above them. Otherwise it may still grow, or be
        // given its sign last.
        if (negative && value < low) || (value as f64 > bottom.abs().max(top.abs()) && digits.len() > whole_digits(bottom).max(whole_digits(top))) {
            return State::Invalid;
        }
        State::Intermediate
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notation {
    Standard,
    #[default]
    Scientific,
}

/// A decimal number between bottom and top with at most `decimals` digits after the point,
/// and an exponent in ScientificNotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoubleValidator {
    pub bottom: f64,
    pub top: f64,
    pub decimals: i32,
    pub notation: Notation,
}

impl Default for DoubleValidator {
    fn default() -> DoubleValidator {
        DoubleValidator { bottom: f64::NEG_INFINITY, top: f64::INFINITY, decimals: 1000, notation: Notation::Scientific }
    }
}

impl DoubleValidator {
    pub fn validate(&self, s: &[u32]) -> State {
        if s.is_empty() {
            return State::Intermediate;
        }

        // [sign] digits [. digits] [e [sign] digits], any part of which may still be
        // missing.
        let at = |i: usize, c: char| s.get(i) == Some(&(c as u32));
        let run = |i: &mut usize| {
            let from = *i;
            while *i < s.len() && digit(s[*i]) {
                *i += 1;
            }
            *i - from
        };
        let mut i = 0;
        if at(0, '+') || at(0, '-') {
            if sign_unusable(s[0], self.bottom, self.top) {
                return State::Invalid;
            }
            i += 1;
        }
        let whole_from = i;
        let leading = run(&mut i) > 0;
        let significant = s[whole_from..i].iter().skip_while(|&&c| c == '0' as u32).count();
        let mut behind = 0;
        if at(i, '.') {
            i += 1;
            behind = run(&mut i);
            if behind as i64 > self.decimals as i64 {
                return State::Invalid;
            }
        }
        let mut unfinished = !leading && behind == 0; // no digit in the number itself
        if self.notation == Notation::Scientific && (at(i, 'e') || at(i, 'E')) {
            i += 1;
            if at(i, '+') || at(i, '-') {
                i += 1;
            }
            if run(&mut i) == 0 {
                unfinished = true;
            }
        }
        if i != s.len() {
            return State::Invalid;
        }
        if unfinished {
            return State::Intermediate;
        }

        let ascii: String = s.iter().map(|&c| c as u8 as char).collect();
        let value: f64 = ascii.parse().unwrap_or(f64::NAN);
        if value >= self.bottom && value <= self.top {
            return State::Acceptable;
        }
        // Without an exponent to move the point, too many whole digits for either
        // bound stays too many.
        if self.notation == Notation::Standard && significant > whole_digits(self.bottom).max(whole_digits(self.top)) {
            return State::Invalid;
        }
        State::Intermediate
    }
}

/// One state of a regular expression rdilc compiled into a Thompson NFA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// one code point inside ranges `a .. a + b` -- outside, with `neg` -- then on
    Class,
    /// one code point that is not a newline, then on
    Any,
    /// on at a and at b
    Split,
    /// on at a
    Jump,
    Match,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inst {
    pub op: Op,
    pub neg: bool,
    pub a: u16,
    pub b: u16,
}

/// The compiled pattern, as static tables: the device matches and never parses one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegexProgram {
    pub insts: &'static [Inst],
    /// pairs, low then high, both inclusive
    pub ranges: &'static [(u32, u32)],
}

/// Matched against the whole text, with Intermediate: the text so far is the start
/// of some match.
pub fn regex_state(p: &RegexProgram, s: &[u32]) -> State {
    if p.insts.is_empty() {
        return State::Acceptable;
    }
    let mut cur: Vec<u16> = Vec::new();
    let mut next: Vec<u16> = Vec::new();
    let mut stack: Vec<u16> = Vec::new();
    let mut mark = vec![0u32; p.insts.len()];
    let mut generation = 1u32;
    // Every state reachable from `pc` without consuming anything, that does consume or
    // matches, into `set`: once each for this step.
    let add = |set: &mut Vec<u16>, pc: u16, generation: u32, mark: &mut Vec<u32>, stack: &mut Vec<u16>| {
        stack.push(pc);
        while let Some(q) = stack.pop() {
            let Some(inst) = p.insts.get(usize::from(q)) else { continue };
            if mark[usize::from(q)] == generation {
                continue;
            }
            mark[usize::from(q)] = generation;
            match inst.op {
                Op::Jump => stack.push(inst.a),
                Op::Split => {
                    stack.push(inst.b);
                    stack.push(inst.a);
                }
                _ => set.push(q),
            }
        }
    };
    add(&mut cur, 0, generation, &mut mark, &mut stack);
    for &ch in s {
        generation += 1;
        next.clear();
        for &q in &cur {
            let inst = p.insts[usize::from(q)];
            let ok = match inst.op {
                Op::Any => ch != u32::from('\n'),
                Op::Class => {
                    let hit = p.ranges[usize::from(inst.a)..usize::from(inst.a) + usize::from(inst.b)].iter().any(|&(lo, hi)| ch >= lo && ch <= hi);
                    hit != inst.neg
                }
                _ => false,
            };
            if ok {
                add(&mut next, q + 1, generation, &mut mark, &mut stack);
            }
        }
        std::mem::swap(&mut cur, &mut next);
        if cur.is_empty() {
            return State::Invalid;
        }
    }
    if cur.iter().any(|&q| p.insts[usize::from(q)].op == Op::Match) { State::Acceptable } else { State::Intermediate }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::textbuffer::utf32_of;
    use State::{Acceptable, Intermediate, Invalid};

    #[test]
    fn int_validator() {
        let v = IntValidator { bottom: 10, top: 500 };
        let s = |t: &str| v.validate(&utf32_of(t));
        assert_eq!((s(""), s("5"), s("50"), s("501"), s("5000"), s("-1"), s("1a"), s("+")), (Intermediate, Intermediate, Acceptable, Intermediate, Invalid, Invalid, Invalid, Intermediate));
        assert_eq!(IntValidator { bottom: 0, top: 5 }.validate(&utf32_of("007")), Invalid);
    }

    #[test]
    fn double_validator() {
        let v = DoubleValidator { bottom: 0.0, top: 100.0, decimals: 2, notation: Notation::Standard };
        let s = |t: &str| v.validate(&utf32_of(t));
        assert_eq!((s("."), s("1.25"), s("1.255"), s("1e2"), s("200"), s("2000"), s("-1")), (Intermediate, Acceptable, Invalid, Invalid, Intermediate, Invalid, Invalid));
        let sci = DoubleValidator::default();
        assert_eq!((sci.validate(&utf32_of("1e")), sci.validate(&utf32_of("1e-3"))), (Intermediate, Acceptable));
    }

    #[test]
    fn regex_so_far_is_intermediate() {
        // a[0-9]+
        static INSTS: [Inst; 5] = [
            Inst { op: Op::Class, neg: false, a: 0, b: 1 },
            Inst { op: Op::Class, neg: false, a: 1, b: 1 },
            Inst { op: Op::Split, neg: false, a: 1, b: 3 },
            Inst { op: Op::Match, neg: false, a: 0, b: 0 },
            Inst { op: Op::Match, neg: false, a: 0, b: 0 },
        ];
        static RANGES: [(u32, u32); 2] = [(97, 97), (48, 57)];
        let p = RegexProgram { insts: &INSTS, ranges: &RANGES };
        let s = |t: &str| regex_state(&p, &utf32_of(t));
        assert_eq!((s(""), s("a"), s("a12"), s("b"), s("a1x")), (Intermediate, Intermediate, Acceptable, Invalid, Invalid));
    }
}
