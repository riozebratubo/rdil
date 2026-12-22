//! Where a line may break: the Unicode Line Breaking Algorithm (UAX #14), every rule,
//! LB1 to LB31, untailored (DIL's `dil_linebreak`), checked against Unicode's
//! LineBreakTest.txt. The class table is `tables::linebreak` (Unicode 17).
//!
//! Rule by rule, in the order UAX #14 gives them: for each place between two characters
//! the first rule that matches decides. LB9 is taken as the standard says: a combining
//! mark or ZWJ after anything but BK, CR, LF, NL, SP and ZW belongs to the character
//! before it, and every later rule sees that character in its place, so the rules work
//! on "units" (a character and its marks). A mark attached to nothing is AL (LB10).

use crate::tables::linebreak::RANGES;

/// Line_Break classes after LB1 (AI, SG, XX are AL; SA is CM or AL; CJ is NS).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
#[allow(clippy::upper_case_acronyms)]
pub enum Class {
    BK, CR, LF, NL, SP, ZW, ZWJ, CM, WJ, GL, BA, HY, HH, NS, CL, CP, EX, SY, IS, OP, QU, B2, CB,
    IN, PR, PO, NU, AL, HL, ID, EB, EM, JL, JV, JT, H2, H3, RI, AP, AK, AS, VI, VF, BB,
}

const ALL: [Class; 44] = {
    use Class::*;
    [
        BK, CR, LF, NL, SP, ZW, ZWJ, CM, WJ, GL, BA, HY, HH, NS, CL, CP, EX, SY, IS, OP, QU, B2, CB, IN, PR, PO,
        NU, AL, HL, ID, EB, EM, JL, JV, JT, H2, H3, RI, AP, AK, AS, VI, VF, BB,
    ]
};

/// East_Asian_Width F, W or H
pub const EAST_ASIAN: u8 = 1;
/// General_Category Pi (an opening quotation mark)
pub const PI: u8 = 2;
/// General_Category Pf
pub const PF: u8 = 4;
/// Extended_Pictographic, and no character assigned yet
pub const PICT_UNASSIGNED: u8 = 8;

/// What may happen before a character.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Break {
    /// no break here
    None = 0,
    /// a line may break here
    Allowed = 1,
    /// a line must break here (after a hard line break)
    Mandatory = 2,
}

fn props(c: char) -> u16 {
    let key = (c as u32) << 11 | 0x7FF;
    // the last range starting at or before c
    let i = RANGES.partition_point(|&r| r <= key);
    (RANGES[i.saturating_sub(1)] & 0x7FF) as u16
}

pub fn class_of(c: char) -> Class {
    ALL[(props(c) & 0x3F) as usize]
}

pub fn flags_of(c: char) -> u8 {
    (props(c) >> 6) as u8
}

struct Text<'a> {
    cp: &'a [char],
    n: usize,
    cls: Vec<Class>,
    fl: Vec<u8>,
    /// the unit each character belongs to (LB9)
    base: Vec<usize>,
}

impl Text<'_> {
    /// The unit's class as the rules after LB9 see it: a mark attached to nothing is AL.
    fn eff(&self, i: usize) -> Class {
        match self.cls[self.base[i]] {
            Class::CM | Class::ZWJ => Class::AL,
            c => c,
        }
    }
    fn flags(&self, i: usize) -> u8 {
        self.fl[self.base[i]]
    }
    fn ea(&self, i: usize) -> bool {
        self.flags(i) & EAST_ASIAN != 0
    }
    fn dotted(&self, i: usize) -> bool {
        self.cp[self.base[i]] == '\u{25CC}'
    }
    /// The unit before the one holding i, or n for none (sot).
    fn before(&self, i: usize) -> usize {
        let b = self.base[i];
        if b == 0 { self.n } else { self.base[b - 1] }
    }
    /// The first unit after the one starting at i, or n (eot).
    fn after(&self, i: usize) -> usize {
        let mut j = i + 1;
        while j < self.n && self.base[j] == self.base[i] {
            j += 1;
        }
        j
    }
    /// Walking back over SP units from the unit holding i: the first that is not one.
    fn skip_sp_back(&self, i: usize) -> usize {
        let mut j = self.base[i];
        while j != self.n && self.eff(j) == Class::SP {
            j = self.before(j);
        }
        j
    }
}

/// Whether a line may break between t.cp[i - 1] and t.cp[i] (0 < i < n).
#[allow(clippy::if_same_then_else)] // one branch per rule, in the rules' order
fn decide(t: &Text, i: usize) -> Break {
    use Class::*;
    let n = t.n;
    let prev_raw = t.cls[i - 1];
    let cur_raw = t.cls[i];

    // LB4, LB5: after a hard line break, a must
    if prev_raw == BK {
        return Break::Mandatory;
    }
    if prev_raw == CR && cur_raw == LF {
        return Break::None;
    }
    if matches!(prev_raw, CR | LF | NL) {
        return Break::Mandatory;
    }
    // LB6: not before one
    if matches!(cur_raw, BK | CR | LF | NL) {
        return Break::None;
    }
    // LB7: not before spaces or ZW
    if matches!(cur_raw, SP | ZW) {
        return Break::None;
    }
    // LB8: after ZW, and the spaces after it
    {
        let mut j = i - 1;
        while j > 0 && t.cls[j] == SP {
            j -= 1;
        }
        if t.cls[j] == ZW {
            return Break::Allowed;
        }
    }
    // LB8a: not after ZWJ
    if prev_raw == ZWJ {
        return Break::None;
    }
    // LB9: a mark belongs to what it follows
    if t.base[i] != i {
        return Break::None;
    }

    let pu = t.base[i - 1]; // the unit before
    let a = t.eff(pu);
    let b = t.eff(i);

    // LB11, LB12, LB12a: word joiners and glue
    if a == WJ || b == WJ || a == GL {
        return Break::None;
    }
    if b == GL && !matches!(a, SP | BA | HY | HH) {
        return Break::None;
    }
    // LB13
    if matches!(b, CL | CP | EX | SY) {
        return Break::None;
    }
    // LB14: OP SP* x
    let x = t.skip_sp_back(pu); // the first unit before that is no space
    let xc = if x == n { SP } else { t.eff(x) };
    if x != n && xc == OP {
        return Break::None;
    }
    // LB15a: an opening quotation mark at the start of something, then spaces
    if x != n && xc == QU && t.flags(x) & PI != 0 {
        let w = t.before(x);
        if w == n || matches!(t.eff(w), BK | CR | LF | NL | OP | QU | GL | SP | ZW) {
            return Break::None;
        }
    }
    // LB15b: a closing quotation mark before the end of something
    if b == QU && t.flags(i) & PF != 0 {
        let nx = t.after(i);
        if nx == n || matches!(t.eff(nx), SP | GL | WJ | CL | QU | CP | EX | IS | SY | BK | CR | LF | NL | ZW) {
            return Break::None;
        }
    }
    // LB15c, LB15d: a space before IS NU breaks; otherwise not before IS
    if a == SP && b == IS {
        let nx = t.after(i);
        if nx != n && t.eff(nx) == NU {
            return Break::Allowed;
        }
    }
    if b == IS {
        return Break::None;
    }
    // LB16, LB17
    if x != n && matches!(xc, CL | CP) && b == NS {
        return Break::None;
    }
    if x != n && xc == B2 && b == B2 {
        return Break::None;
    }
    // LB18: after spaces
    if a == SP {
        return Break::Allowed;
    }
    // LB19: not around quotation marks that are not opening (before) or closing (after)
    if b == QU && t.flags(i) & PI == 0 {
        return Break::None;
    }
    if a == QU && t.flags(pu) & PF == 0 {
        return Break::None;
    }
    // LB19a: nor round any quotation mark outside East Asian text
    if b == QU {
        if !t.ea(pu) {
            return Break::None;
        }
        let nx = t.after(i);
        if nx == n || !t.ea(nx) {
            return Break::None;
        }
    }
    if a == QU {
        if !t.ea(i) {
            return Break::None;
        }
        let w = t.before(pu);
        if w == n || !t.ea(w) {
            return Break::None;
        }
    }
    // LB20: round contingent breaks
    if a == CB || b == CB {
        return Break::Allowed;
    }
    // LB20a: not after a hyphen that starts a word
    if matches!(a, HY | HH) && matches!(b, AL | HL) {
        let w = t.before(pu);
        if w == n || matches!(t.eff(w), BK | CR | LF | NL | SP | ZW | CB | GL) {
            return Break::None;
        }
    }
    // LB21
    if matches!(b, BA | HH | HY | NS) || a == BB {
        return Break::None;
    }
    // LB21a: not after a Hebrew letter and a hyphen
    if matches!(a, HY | HH) && b != HL {
        let w = t.before(pu);
        if w != n && t.eff(w) == HL {
            return Break::None;
        }
    }
    // LB21b
    if a == SY && b == HL {
        return Break::None;
    }
    // LB22
    if b == IN {
        return Break::None;
    }
    // LB23, LB23a, LB24: letters, numbers, prefixes and postfixes
    if (matches!(a, AL | HL) && b == NU) || (a == NU && matches!(b, AL | HL)) {
        return Break::None;
    }
    if (a == PR && matches!(b, ID | EB | EM)) || (matches!(a, ID | EB | EM) && b == PO) {
        return Break::None;
    }
    if (matches!(a, PR | PO) && matches!(b, AL | HL)) || (matches!(a, AL | HL) && matches!(b, PR | PO)) {
        return Break::None;
    }
    // LB25: numbers
    if matches!(a, PR | PO) {
        if b == NU {
            return Break::None;
        }
        if matches!(b, OP | HY) {
            let nx = t.after(i);
            if nx != n && t.eff(nx) == NU {
                return Break::None;
            }
        }
    }
    if matches!(a, OP | HY | IS) && b == NU {
        return Break::None;
    }
    {
        // whether the units from w back are NU (NU | SY | IS)*
        let number_before = |mut w: usize| {
            while w != n && matches!(t.eff(w), NU | SY | IS) {
                if t.eff(w) == NU {
                    return true;
                }
                w = t.before(w);
            }
            false
        };
        if matches!(b, NU | SY | IS | CL | CP) && number_before(pu) {
            return Break::None;
        }
        if matches!(b, PO | PR) {
            let mut w = pu;
            if matches!(t.eff(w), CL | CP) {
                w = t.before(w);
            }
            if number_before(w) {
                return Break::None;
            }
        }
    }
    // LB26, LB27: Korean syllable blocks
    if (a == JL && matches!(b, JL | JV | H2 | H3))
        || (matches!(a, JV | H2) && matches!(b, JV | JT))
        || (matches!(a, JT | H3) && b == JT)
    {
        return Break::None;
    }
    if (matches!(a, JL | JV | JT | H2 | H3) && b == PO) || (a == PR && matches!(b, JL | JV | JT | H2 | H3)) {
        return Break::None;
    }
    // LB28
    if matches!(a, AL | HL) && matches!(b, AL | HL) {
        return Break::None;
    }
    // LB28a: Brahmic orthographic syllables
    {
        let a_base = matches!(a, AK | AS) || t.dotted(pu);
        let b_base = matches!(b, AK | AS) || t.dotted(i);
        if a == AP && b_base {
            return Break::None;
        }
        if a_base && matches!(b, VF | VI) {
            return Break::None;
        }
        if a == VI && (b == AK || t.dotted(i)) {
            let w = t.before(pu);
            if w != n && (matches!(t.eff(w), AK | AS) || t.dotted(w)) {
                return Break::None;
            }
        }
        if a_base && b_base {
            let nx = t.after(i);
            if nx != n && t.eff(nx) == VF {
                return Break::None;
            }
        }
    }
    // LB29
    if a == IS && matches!(b, AL | HL) {
        return Break::None;
    }
    // LB30: not between a letter or number and a parenthesis that is not East Asian
    if matches!(a, AL | HL | NU) && b == OP && !t.ea(i) {
        return Break::None;
    }
    if a == CP && !t.ea(pu) && matches!(b, AL | HL | NU) {
        return Break::None;
    }
    // LB30a: regional indicators in pairs
    if a == RI && b == RI {
        let mut count = 0;
        let mut w = pu;
        while w != n && t.eff(w) == RI {
            count += 1;
            w = t.before(w);
        }
        if count % 2 == 1 {
            return Break::None;
        }
    }
    // LB30b: emoji modifiers
    if b == EM && (a == EB || t.flags(pu) & PICT_UNASSIGNED != 0) {
        return Break::None;
    }
    // LB31
    Break::Allowed
}

/// out[i], for i in 0..=n: whether a line may or must break before cp[i]. out[0] is
/// None (LB2) and out[n] Mandatory (LB3).
pub fn breaks(cp: &[char]) -> Vec<Break> {
    let n = cp.len();
    let mut out = vec![Break::None; n + 1];
    if n == 0 {
        out[0] = Break::Mandatory;
        return out;
    }
    let mut t = Text { cp, n, cls: Vec::with_capacity(n), fl: Vec::with_capacity(n), base: Vec::with_capacity(n) };
    for (i, &c) in cp.iter().enumerate() {
        let p = props(c);
        let cls = ALL[(p & 0x3F) as usize];
        t.cls.push(cls);
        t.fl.push((p >> 6) as u8);
        t.base.push(i);
        // LB9: a mark or ZWJ after anything but these joins what is before it
        if i > 0 && matches!(cls, Class::CM | Class::ZWJ) {
            let b = t.cls[t.base[i - 1]];
            if !matches!(b, Class::BK | Class::CR | Class::LF | Class::NL | Class::SP | Class::ZW) {
                t.base[i] = t.base[i - 1];
            }
        }
    }
    for (i, slot) in out.iter_mut().enumerate().take(n).skip(1) {
        *slot = decide(&t, i);
    }
    out[n] = Break::Mandatory;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(s: &str) -> Vec<usize> {
        let cps: Vec<char> = s.chars().collect();
        breaks(&cps).iter().enumerate().filter(|(_, b)| **b == Break::Allowed).map(|(i, _)| i).collect()
    }

    #[test]
    fn words_and_numbers() {
        assert_eq!(allowed("hello world"), [6]);
        assert_eq!(allowed("costs $(12.35) now"), [6, 15]);
        assert_eq!(allowed("well-known"), [5]);
        assert_eq!(class_of('a'), Class::AL);
        assert_eq!(class_of('\u{3002}'), Class::CL);
    }
}
