//! Running a pattern: the backtracking machine (DIL's dil_regex_run.cpp and the shared
//! helpers of dil_regex.h / dil_regex.cpp). The interpreter runs a `Program`; a matcher
//! rdilc compiles from a literal (R3) uses the same helpers, so both answer alike.

use crate::program::{Op, Program, Range, flag};
use rdil_text::unicode;

/// A match that runs longer than this many steps is given up as no match: what keeps a
/// pattern such as (a+)+b from freezing the frame on a long input.
pub const STEP_BUDGET: i64 = 4_000_000;

/// What a matcher runs against: the subject as code points, where to start, and where
/// the captures go (2 * groups, -1 for unset).
pub struct Ctx<'a> {
    pub s: &'a [u32],
    pub start: i32,
    pub caps: &'a mut [i32],
    /// the interpreter's program; a compiled matcher has none
    pub prog: Option<&'a Program>,
    /// what is left of the step budget
    pub steps: i64,
}

impl Ctx<'_> {
    #[inline]
    pub fn n(&self) -> i32 {
        self.s.len() as i32
    }
}

/// A matcher: tries a match starting exactly at `c.start`. On success the whole match is
/// caps[0]..caps[1].
pub type MatchFn = fn(&mut Ctx) -> bool;

/// JavaScript's Canonicalize: what a character is compared as under the i flag. With u,
/// its simple case folding. Without, its upper case -- unless that is several characters
/// (U+00DF), or ASCII from a character that is not (U+017F 's', U+0131 'I'), or the
/// character is past the BMP: then itself.
pub fn canon(c: u32, unicode_flag: bool) -> u32 {
    let ch = char::from_u32(c).unwrap_or('\u{FFFD}');
    if unicode_flag {
        return unicode::fold_char(ch) as u32;
    }
    if c < 0x80 {
        return if (0x61..=0x7A).contains(&c) { c - 32 } else { c };
    }
    if c > 0xFFFF || unicode::upper_expands(ch) {
        return c;
    }
    let u = unicode::simple_upper(ch) as u32;
    if u < 0x80 { c } else { u }
}

/// A character against a canonical one.
pub fn same_canon(c: u32, canonical: u32, unicode_flag: bool) -> bool {
    c == canonical || canon(c, unicode_flag) == canonical
}

/// A class's ranges (sorted and apart) against a character; under i, its canonical form
/// too (the class was closed over canon() when it was made).
pub fn in_ranges(r: &[Range], c: u32, icase: bool, unicode_flag: bool) -> bool {
    let has = |x: u32| {
        let k = r.partition_point(|g| g.lo <= x);
        k > 0 && x <= r[k - 1].hi
    };
    if has(c) {
        return true;
    }
    if !icase {
        return false;
    }
    let k = canon(c, unicode_flag);
    k != c && has(k)
}

fn same_text(x: u32, y: u32, icase: bool, unicode_flag: bool) -> bool {
    x == y || (icase && canon(x, unicode_flag) == canon(y, unicode_flag))
}

/// A back reference to group `g` at `pos`: advances pos past it, or false. A group that
/// took no part matches the empty string, as in JavaScript.
pub fn backref(c: &Ctx, g: i32, pos: &mut i32, icase: bool, unicode_flag: bool) -> bool {
    let (a, b) = (c.caps[2 * g as usize], c.caps[2 * g as usize + 1]);
    if a < 0 || b < 0 {
        return true;
    }
    let len = b - a;
    if *pos + len > c.n() {
        return false;
    }
    for k in 0..len {
        if !same_text(c.s[(a + k) as usize], c.s[(*pos + k) as usize], icase, unicode_flag) {
            return false;
        }
    }
    *pos += len;
    true
}

/// ...inside a lookbehind: the group's text ending at `pos`, which moves left.
pub fn backref_back(c: &Ctx, g: i32, pos: &mut i32, icase: bool, unicode_flag: bool) -> bool {
    let (a, b) = (c.caps[2 * g as usize], c.caps[2 * g as usize + 1]);
    if a < 0 || b < 0 {
        return true;
    }
    let len = b - a;
    if *pos - len < 0 {
        return false;
    }
    for k in 0..len {
        if !same_text(c.s[(a + k) as usize], c.s[(*pos - len + k) as usize], icase, unicode_flag) {
            return false;
        }
    }
    *pos -= len;
    true
}

/// JavaScript's \w (with i and u: U+017F and U+212A too).
#[inline]
pub fn word(c: u32, iu: bool) -> bool {
    (0x61..=0x7A).contains(&c)
        || (0x41..=0x5A).contains(&c)
        || (0x30..=0x39).contains(&c)
        || c == 0x5F
        || (iu && (c == 0x17F || c == 0x212A))
}

#[inline]
pub fn line_end(c: u32) -> bool {
    c == 0x0A || c == 0x0D || c == 0x2028 || c == 0x2029
}

#[inline]
pub fn at_bol(c: &Ctx, pos: i32, multiline: bool) -> bool {
    pos == 0 || (multiline && line_end(c.s[pos as usize - 1]))
}

#[inline]
pub fn at_eol(c: &Ctx, pos: i32, multiline: bool) -> bool {
    pos == c.n() || (multiline && line_end(c.s[pos as usize]))
}

#[inline]
pub fn at_word_boundary(c: &Ctx, pos: i32, iu: bool) -> bool {
    let before = pos > 0 && word(c.s[pos as usize - 1], iu);
    let after = pos < c.n() && word(c.s[pos as usize], iu);
    before != after
}

/// What the machine undoes as it backs up.
#[derive(Clone, Copy, Debug)]
enum Frame {
    /// a branch to resume at (pc, pos)
    Branch(i32, i32),
    /// put caps[i] back to the value
    Cap(usize, i32),
    /// put regs[i] back to the value
    Reg(usize, i32),
}

/// The backtracking stack a compiled matcher and the interpreter share.
#[derive(Debug, Default)]
pub struct Backtrack {
    st: Vec<Frame>,
}

impl Backtrack {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn branch(&mut self, pc: i32, pos: i32) {
        self.st.push(Frame::Branch(pc, pos));
    }

    #[inline]
    pub fn save(&mut self, caps: &mut [i32], i: usize, pos: i32) {
        self.st.push(Frame::Cap(i, caps[i]));
        caps[i] = pos;
    }

    /// caps[i] was `old` before something this stack did not record changed it (a
    /// lookaround's own pass): backing up past here puts it back.
    #[inline]
    pub fn keep(&mut self, i: usize, old: i32) {
        self.st.push(Frame::Cap(i, old));
    }

    #[inline]
    pub fn mark(&mut self, regs: &mut [i32], r: usize, pos: i32) {
        self.st.push(Frame::Reg(r, regs[r]));
        regs[r] = pos;
    }

    /// Backs up to the last branch: its (pc, pos), or None when there is none left.
    pub fn fail(&mut self, caps: &mut [i32], regs: &mut [i32]) -> Option<(i32, i32)> {
        while let Some(f) = self.st.pop() {
            match f {
                Frame::Cap(i, v) => caps[i] = v,
                Frame::Reg(i, v) => regs[i] = v,
                Frame::Branch(pc, pos) => return Some((pc, pos)),
            }
        }
        None
    }
}

fn run(c: &mut Ctx, p: &Program, mut pc: i32, mut pos: i32, regs: &mut [i32]) -> bool {
    let icase = p.flags & flag::IGNORE_CASE != 0;
    let uni = p.flags & flag::UNICODE != 0;
    let iu = icase && uni;
    let multi = p.flags & flag::MULTILINE != 0;
    let dotall = p.flags & flag::DOT_ALL != 0;
    let mut bt = Backtrack::new();
    let n = c.n();
    loop {
        c.steps -= 1;
        if c.steps < 0 {
            return false;
        }
        let ins = p.code[pc as usize];
        let ok = match ins.op {
            Op::Char => {
                let ok = pos < n && {
                    let x = c.s[pos as usize];
                    if icase { same_canon(x, ins.a as u32, uni) } else { x == ins.a as u32 }
                };
                if ok {
                    pos += 1;
                    pc += 1;
                }
                ok
            }
            Op::Any => {
                let ok = pos < n && (dotall || !line_end(c.s[pos as usize]));
                if ok {
                    pos += 1;
                    pc += 1;
                }
                ok
            }
            Op::Class => {
                let r = &p.classes[ins.a as usize];
                let ok = pos < n && in_ranges(r, c.s[pos as usize], icase, uni) != ins.neg;
                if ok {
                    pos += 1;
                    pc += 1;
                }
                ok
            }
            Op::Split => {
                bt.branch(ins.b, pos);
                pc = ins.a;
                true
            }
            Op::Jmp => {
                pc = ins.a;
                true
            }
            Op::Save => {
                bt.save(c.caps, ins.a as usize, pos);
                pc += 1;
                true
            }
            Op::Bol => {
                let ok = at_bol(c, pos, multi);
                pc += i32::from(ok);
                ok
            }
            Op::Eol => {
                let ok = at_eol(c, pos, multi);
                pc += i32::from(ok);
                ok
            }
            Op::WordB => {
                let ok = at_word_boundary(c, pos, iu) != ins.neg;
                pc += i32::from(ok);
                ok
            }
            Op::BackRef => {
                let ok = backref(c, ins.a, &mut pos, icase, uni);
                pc += i32::from(ok);
                ok
            }
            Op::Mark => {
                bt.mark(regs, ins.a as usize, pos);
                pc += 1;
                true
            }
            Op::Progress => {
                let ok = regs[ins.a as usize] != pos;
                pc += i32::from(ok);
                ok
            }
            Op::Look => {
                let snap: Vec<i32> = c.caps[..2 * p.groups].to_vec();
                let found = run(c, p, pc + 1, pos, regs);
                if found && ins.neg {
                    c.caps[..snap.len()].copy_from_slice(&snap);
                }
                // what a lookaround that matched captured stays, but backing up past it
                // takes it back, as for any capture
                if found && !ins.neg {
                    for (i, &old) in snap.iter().enumerate() {
                        if c.caps[i] != old {
                            bt.keep(i, old);
                        }
                    }
                }
                let ok = found != ins.neg;
                if ok {
                    pc = ins.a;
                }
                ok
            }
            Op::CharB => {
                let ok = pos > 0 && {
                    let x = c.s[pos as usize - 1];
                    if icase { same_canon(x, ins.a as u32, uni) } else { x == ins.a as u32 }
                };
                if ok {
                    pos -= 1;
                    pc += 1;
                }
                ok
            }
            Op::AnyB => {
                let ok = pos > 0 && (dotall || !line_end(c.s[pos as usize - 1]));
                if ok {
                    pos -= 1;
                    pc += 1;
                }
                ok
            }
            Op::ClassB => {
                let r = &p.classes[ins.a as usize];
                let ok = pos > 0 && in_ranges(r, c.s[pos as usize - 1], icase, uni) != ins.neg;
                if ok {
                    pos -= 1;
                    pc += 1;
                }
                ok
            }
            Op::BackRefB => {
                let ok = backref_back(c, ins.a, &mut pos, icase, uni);
                pc += i32::from(ok);
                ok
            }
            Op::Reset => {
                for i in ins.a as usize..ins.b as usize {
                    if c.caps[i] != -1 {
                        bt.save(c.caps, i, -1);
                    }
                }
                pc += 1;
                true
            }
            Op::LookEnd | Op::Match => return true,
        };
        if !ok {
            match bt.fail(c.caps, regs) {
                Some((p2, q)) => {
                    pc = p2;
                    pos = q;
                }
                None => return false,
            }
        }
    }
}

/// The interpreter: runs `c.prog` from `c.start`.
pub fn interpret(c: &mut Ctx) -> bool {
    let p = c.prog.expect("interpret runs a program");
    let mut regs = vec![-1i32; p.regs.max(1)];
    run(c, p, 0, c.start, &mut regs)
}
